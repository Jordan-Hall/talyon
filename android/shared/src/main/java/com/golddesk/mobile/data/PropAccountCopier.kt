package com.golddesk.mobile.data

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlin.math.floor
import kotlin.math.max

/**
 * Prop-firm / funded challenge guardrails per account + Local Account Copier
 * (risk-scaled mirroring from a leader account to opt-in follower accounts).
 */
@Serializable
data class PropAccountRules(
    val accountId: String,
    val startBalance: Double = 10_000.0,
    val dailyDdLimitPct: Double = 5.0,
    val maxDdLimitPct: Double = 10.0,
    val profitTargetPct: Double = 8.0,
    val enabled: Boolean = false,
)

data class PropAccountProgress(
    val dailyDdUsedPct: Double,
    val dailyDdRemainingCash: Double,
    val maxDdUsedPct: Double,
    val maxDdRemainingCash: Double,
    val profitProgressPct: Double,
    val profitRemainingCash: Double,
)

enum class CopyScalingMode(val label: String) {
    EQUITY_RATIO("Match equity ratio"),
    RISK_MULTIPLIER("Lot multiplier"),
    FIXED_LOT("Fixed lot"),
}

@Serializable
data class CopierFollowerRule(
    val followerAccountId: String,
    val enabled: Boolean = false,
    val mode: String = CopyScalingMode.EQUITY_RATIO.name,
    val multiplier: Double = 1.0,
    val fixedLots: Double = 0.01,
    val maxSlippagePips: Double = 5.0,
    val invertSide: Boolean = false,
)

@Serializable
data class LocalCopierConfig(
    val leaderAccountId: String = "",
    val active: Boolean = false,
    val followers: List<CopierFollowerRule> = emptyList(),
)

object PropAccountMath {
    fun progress(
        rules: PropAccountRules,
        equity: Double,
        dayStartEquity: Double,
    ): PropAccountProgress {
        val base = rules.startBalance.coerceAtLeast(1.0)
        val dayBase = dayStartEquity.takeIf { it > 0.0 } ?: base
        val dailyLoss = max(0.0, dayBase - equity)
        val dailyLimitCash = dayBase * rules.dailyDdLimitPct / 100.0
        val dailyUsed = if (dailyLimitCash > 0.0) (dailyLoss / dailyLimitCash * 100.0).coerceIn(0.0, 100.0) else 0.0

        val totalLoss = max(0.0, base - equity)
        val maxLimitCash = base * rules.maxDdLimitPct / 100.0
        val maxUsed = if (maxLimitCash > 0.0) (totalLoss / maxLimitCash * 100.0).coerceIn(0.0, 100.0) else 0.0

        val totalGain = max(0.0, equity - base)
        val targetCash = base * rules.profitTargetPct / 100.0
        val profitProg = if (targetCash > 0.0) (totalGain / targetCash * 100.0).coerceIn(0.0, 100.0) else 0.0

        return PropAccountProgress(
            dailyDdUsedPct = dailyUsed,
            dailyDdRemainingCash = max(0.0, dailyLimitCash - dailyLoss),
            maxDdUsedPct = maxUsed,
            maxDdRemainingCash = max(0.0, maxLimitCash - totalLoss),
            profitProgressPct = profitProg,
            profitRemainingCash = max(0.0, targetCash - totalGain),
        )
    }

    /** Compute risk-scaled follower lot size snapped to broker min/step/max. */
    fun followerLots(
        leaderLots: Double,
        leaderEquity: Double,
        followerEquity: Double,
        rule: CopierFollowerRule,
        spec: CoreSpec,
    ): Double {
        val mode = runCatching { CopyScalingMode.valueOf(rule.mode) }.getOrDefault(CopyScalingMode.EQUITY_RATIO)
        val raw = when (mode) {
            CopyScalingMode.EQUITY_RATIO -> {
                val ratio = if (leaderEquity > 0.0) followerEquity / leaderEquity else 1.0
                leaderLots * ratio * rule.multiplier.coerceIn(0.1, 10.0)
            }
            CopyScalingMode.RISK_MULTIPLIER -> leaderLots * rule.multiplier.coerceIn(0.05, 10.0)
            CopyScalingMode.FIXED_LOT -> rule.fixedLots
        }
        val step = spec.volumeStep.takeIf { it > 0.0 } ?: 0.01
        val minV = spec.volumeMin.takeIf { it > 0.0 } ?: 0.01
        val maxV = spec.volumeMax.takeIf { it > 0.0 } ?: 100.0
        return (floor(raw / step) * step).coerceIn(minV, maxV)
    }
}

object PropAndCopierStore {
    private val json = Json { ignoreUnknownKeys = true; encodeDefaults = true }

    fun loadPropRules(context: android.content.Context, accountId: String): PropAccountRules {
        val sp = context.applicationContext.getSharedPreferences("gd-prop-copier", android.content.Context.MODE_PRIVATE)
        val raw = sp.getString("prop_$accountId", null) ?: return PropAccountRules(accountId)
        return runCatching { json.decodeFromString(PropAccountRules.serializer(), raw) }.getOrDefault(PropAccountRules(accountId))
    }

    fun savePropRules(context: android.content.Context, rules: PropAccountRules) {
        val sp = context.applicationContext.getSharedPreferences("gd-prop-copier", android.content.Context.MODE_PRIVATE)
        sp.edit().putString("prop_${rules.accountId}", json.encodeToString(PropAccountRules.serializer(), rules)).apply()
    }

    fun loadCopier(context: android.content.Context): LocalCopierConfig {
        val sp = context.applicationContext.getSharedPreferences("gd-prop-copier", android.content.Context.MODE_PRIVATE)
        val raw = sp.getString("local_copier", null) ?: return LocalCopierConfig()
        return runCatching { json.decodeFromString(LocalCopierConfig.serializer(), raw) }.getOrDefault(LocalCopierConfig())
    }

    fun saveCopier(context: android.content.Context, config: LocalCopierConfig) {
        val sp = context.applicationContext.getSharedPreferences("gd-prop-copier", android.content.Context.MODE_PRIVATE)
        sp.edit().putString("local_copier", json.encodeToString(LocalCopierConfig.serializer(), config)).apply()
    }
}
