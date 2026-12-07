package com.golddesk.mobile.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import java.util.Locale
import kotlin.math.abs

private const val DIAG_MINUS = "\u2212"

/** Wire models mirroring `gd-pine/src/portfolio.rs`. */
@Serializable
data class ExcursionSummaryModel(
    @SerialName("avg_mae_pct") val avgMaePct: Double = 0.0,
    @SerialName("avg_mfe_pct") val avgMfePct: Double = 0.0,
    @SerialName("avg_win_mae_pct") val avgWinMaePct: Double = 0.0,
    @SerialName("avg_loss_mfe_pct") val avgLossMfePct: Double = 0.0,
    @SerialName("edge_ratio") val edgeRatio: Double = 0.0,
    @SerialName("avg_exit_efficiency") val avgExitEfficiency: Double = 0.0,
    @SerialName("suggested_stop_mae_p90_pct") val suggestedStopMaeP90Pct: Double = 0.0,
    @SerialName("suggested_tp_mfe_p50_pct") val suggestedTpMfeP50Pct: Double = 0.0,
)

@Serializable
data class WalkForwardWindowModel(
    val fold: Int = 0,
    @SerialName("is_bars") val isBars: Int = 0,
    @SerialName("oos_bars") val oosBars: Int = 0,
    @SerialName("is_return_pct") val isReturnPct: Double = 0.0,
    @SerialName("oos_return_pct") val oosReturnPct: Double = 0.0,
    @SerialName("is_sharpe") val isSharpe: Double = 0.0,
    @SerialName("oos_sharpe") val oosSharpe: Double = 0.0,
    @SerialName("oos_profit_factor") val oosProfitFactor: Double = 0.0,
    @SerialName("oos_trades") val oosTrades: Int = 0,
    val passed: Boolean = false,
)

@Serializable
data class RollingWalkForwardModel(
    val windows: List<WalkForwardWindowModel> = emptyList(),
    @SerialName("passed_windows") val passedWindows: Int = 0,
    @SerialName("total_windows") val totalWindows: Int = 0,
    @SerialName("stability_score_pct") val stabilityScorePct: Double = 0.0,
    @SerialName("avg_oos_sharpe") val avgOosSharpe: Double = 0.0,
    @SerialName("avg_oos_profit_factor") val avgOosProfitFactor: Double = 0.0,
    @SerialName("oos_degradation_ratio") val oosDegradationRatio: Double = 0.0,
    val verdict: String = "",
)

@Serializable
data class PortfolioSymbolRow(
    val symbol: String = "",
    @SerialName("net_profit") val netProfit: Double = 0.0,
    @SerialName("net_profit_pct") val netProfitPct: Double = 0.0,
    val trades: Int = 0,
    @SerialName("win_rate_pct") val winRatePct: Double = 0.0,
    @SerialName("profit_factor") val profitFactor: Double = 0.0,
    @SerialName("max_drawdown_pct") val maxDrawdownPct: Double = 0.0,
    val sharpe: Double = 0.0,
)

@Serializable
data class PortfolioCorrelationModel(
    @SerialName("symbol_a") val symbolA: String = "",
    @SerialName("symbol_b") val symbolB: String = "",
    val correlation: Double = 0.0,
)

@Serializable
data class PortfolioReportModel(
    val symbols: List<PortfolioSymbolRow> = emptyList(),
    val correlations: List<PortfolioCorrelationModel> = emptyList(),
    @SerialName("total_net_profit") val totalNetProfit: Double = 0.0,
    @SerialName("total_net_profit_pct") val totalNetProfitPct: Double = 0.0,
    @SerialName("portfolio_max_dd_pct") val portfolioMaxDdPct: Double = 0.0,
    @SerialName("portfolio_sharpe") val portfolioSharpe: Double = 0.0,
    @SerialName("diversification_ratio") val diversificationRatio: Double = 1.0,
)

/**
 * Drawdown heat & target capture (MAE / MFE) visual diagnostic panel.
 */
@Composable
fun ExcursionDiagnosticsCard(summary: ExcursionSummaryModel, modifier: Modifier = Modifier) {
    val lossColor = LossRed
    val winColor = ProfitGreen
    val accent = MaterialTheme.colorScheme.primary
    val neutral = MaterialTheme.colorScheme.outline

    Surface(
        modifier = modifier.fillMaxWidth(),
        color = MaterialTheme.colorScheme.surfaceContainerLow,
        shape = RoundedCornerShape(Radius.card),
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
    ) {
        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text("Drawdown heat & target capture", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                    Text("How far trades move against you vs in your favour before exit", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                val strong = summary.edgeRatio >= 1.5
                Surface(
                    shape = RoundedCornerShape(Radius.chip),
                    color = (if (strong) winColor else WarnAmber).copy(alpha = 0.16f),
                ) {
                    Text(
                        "${if (strong) "▲ " else "● "}Ratio ${fmt2(summary.edgeRatio)}x",
                        style = MaterialTheme.typography.labelSmall,
                        fontWeight = FontWeight.SemiBold,
                        color = if (strong) winColor else WarnAmber,
                        modifier = Modifier.padding(horizontal = 8.dp, vertical = 4.dp),
                    )
                }
            }

            // Visual Excursion Range Bar: [−Avg MAE] ◄── 0 (Entry) ──► [+Avg MFE] with exit marker
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Canvas(modifier = Modifier.fillMaxWidth().height(26.dp)) {
                    val w = size.width
                    val cy = size.height / 2f
                    val mae = abs(summary.avgMaePct).coerceAtLeast(0.01)
                    val mfe = abs(summary.avgMfePct).coerceAtLeast(0.01)
                    val span = mae + mfe
                    val zeroX = ((mae / span) * w).toFloat().coerceIn(w * 0.15f, w * 0.85f)
                    val captureFrac = summary.avgExitEfficiency.toFloat().coerceIn(0f, 1f)
                    val exitX = zeroX + (w - zeroX) * captureFrac

                    // Background track
                    drawRoundRect(
                        color = neutral.copy(alpha = 0.25f),
                        topLeft = Offset(0f, cy - 5f),
                        size = Size(w, 10f),
                        cornerRadius = CornerRadius(5f, 5f),
                    )
                    // Adverse heat left of entry
                    drawRoundRect(
                        color = lossColor.copy(alpha = 0.72f),
                        topLeft = Offset(0f, cy - 5f),
                        size = Size(zeroX, 10f),
                        cornerRadius = CornerRadius(5f, 5f),
                    )
                    // Favourable excursion right of entry
                    drawRoundRect(
                        color = winColor.copy(alpha = 0.32f),
                        topLeft = Offset(zeroX, cy - 5f),
                        size = Size((w - zeroX).coerceAtLeast(2f), 10f),
                        cornerRadius = CornerRadius(5f, 5f),
                    )
                    // Captured profit fill
                    drawRoundRect(
                        color = winColor.copy(alpha = 0.85f),
                        topLeft = Offset(zeroX, cy - 5f),
                        size = Size((exitX - zeroX).coerceAtLeast(2f), 10f),
                        cornerRadius = CornerRadius(5f, 5f),
                    )
                    // Entry zero line
                    drawLine(color = Color.White.copy(alpha = 0.85f), start = Offset(zeroX, 2f), end = Offset(zeroX, size.height - 2f), strokeWidth = 2.5f)
                    // Actual exit capture marker
                    drawCircle(color = accent, radius = 6f, center = Offset(exitX, cy))
                }
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                    Text("▼ $DIAG_MINUS${fmt2(summary.avgMaePct)}% avg heat", style = MaterialTheme.typography.labelSmall, color = lossColor)
                    Text("Captured ${fmt1(summary.avgExitEfficiency * 100.0)}%", style = MaterialTheme.typography.labelSmall, color = accent, fontWeight = FontWeight.SemiBold)
                    Text("▲ +${fmt2(summary.avgMfePct)}% peak", style = MaterialTheme.typography.labelSmall, color = winColor)
                }
            }

            HorizontalDivider()

            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                DiagTile("Stop guide (90% wins)", "$DIAG_MINUS${fmt2(summary.suggestedStopMaeP90Pct)}%", lossColor, Modifier.weight(1f))
                DiagTile("Target guide (median)", "+${fmt2(summary.suggestedTpMfeP50Pct)}%", winColor, Modifier.weight(1f))
            }
        }
    }
}

/**
 * Rolling walk-forward consistency panel with visual pass/fail fold strips.
 */
@Composable
fun WalkForwardConsistencyCard(wfo: RollingWalkForwardModel, modifier: Modifier = Modifier) {
    val robust = wfo.stabilityScorePct >= 60.0
    val badgeTint = if (robust) ProfitGreen else if (wfo.stabilityScorePct >= 40.0) WarnAmber else LossRed

    Surface(
        modifier = modifier.fillMaxWidth(),
        color = MaterialTheme.colorScheme.surfaceContainerLow,
        shape = RoundedCornerShape(Radius.card),
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
    ) {
        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text("Walk-forward consistency", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                    Text(
                        "${wfo.passedWindows} of ${wfo.totalWindows} unseen windows passed · ${wfo.verdict}",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                Surface(shape = RoundedCornerShape(Radius.chip), color = badgeTint.copy(alpha = 0.16f)) {
                    Text(
                        "${if (robust) "✓ " else "▲ "}${fmt1(wfo.stabilityScorePct)}%",
                        style = MaterialTheme.typography.labelSmall,
                        fontWeight = FontWeight.SemiBold,
                        color = badgeTint,
                        modifier = Modifier.padding(horizontal = 8.dp, vertical = 4.dp),
                    )
                }
            }

            // Visual fold pass/fail strip
            if (wfo.windows.isNotEmpty()) {
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    wfo.windows.forEach { w ->
                        val c = if (w.passed) ProfitGreen else LossRed
                        Column(
                            modifier = Modifier
                                .weight(1f)
                                .clip(RoundedCornerShape(Radius.chip))
                                .background(c.copy(alpha = 0.14f))
                                .padding(vertical = 8.dp, horizontal = 4.dp),
                            horizontalAlignment = Alignment.CenterHorizontally,
                            verticalArrangement = Arrangement.spacedBy(2.dp),
                        ) {
                            Text(if (w.passed) "✓" else "✕", fontSize = 12.sp, fontWeight = FontWeight.Bold, color = c)
                            Text("W${w.fold}", fontSize = 10.sp, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            Text(signedPct(w.oosReturnPct), fontSize = 11.sp, fontWeight = FontWeight.SemiBold, color = c, maxLines = 1)
                        }
                    }
                }
            }

            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                DiagTile("Avg unseen Sharpe", fmt2(wfo.avgOosSharpe), if (wfo.avgOosSharpe > 0) ProfitGreen else LossRed, Modifier.weight(1f))
                DiagTile("Avg unseen PF", fmt2(wfo.avgOosProfitFactor), if (wfo.avgOosProfitFactor >= 1.15) ProfitGreen else WarnAmber, Modifier.weight(1f))
                DiagTile("Unseen / train", "${fmt2(wfo.oosDegradationRatio)}x", MaterialTheme.colorScheme.onSurface, Modifier.weight(1f))
            }
        }
    }
}

/**
 * Multi-market test & colour-coded N×N correlation grid.
 */
@Composable
fun MultiMarketCorrelationCard(portfolio: PortfolioReportModel, modifier: Modifier = Modifier) {
    val syms = portfolio.symbols.map { it.symbol }
    val corrLookup = buildMap {
        for (c in portfolio.correlations) {
            put(c.symbolA to c.symbolB, c.correlation)
            put(c.symbolB to c.symbolA, c.correlation)
        }
    }

    Surface(
        modifier = modifier.fillMaxWidth(),
        color = MaterialTheme.colorScheme.surfaceContainerLow,
        shape = RoundedCornerShape(Radius.card),
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
    ) {
        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text("Multi-market test", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                    Text("${syms.size} markets · diversification ${fmt2(portfolio.diversificationRatio)}x", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                Text(
                    "${if (portfolio.totalNetProfitPct >= 0) "▲ " else "▼ "}${signedPct(portfolio.totalNetProfitPct)}",
                    style = MaterialTheme.typography.titleMedium,
                    fontWeight = FontWeight.SemiBold,
                    color = if (portfolio.totalNetProfitPct >= 0) ProfitGreen else LossRed,
                )
            }

            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                DiagTile("Portfolio Sharpe", fmt2(portfolio.portfolioSharpe), MaterialTheme.colorScheme.onSurface, Modifier.weight(1f))
                DiagTile("Portfolio max DD", "$DIAG_MINUS${fmt1(portfolio.portfolioMaxDdPct)}%", LossRed, Modifier.weight(1f))
                DiagTile("Diversification", "${fmt2(portfolio.diversificationRatio)}x", if (portfolio.diversificationRatio >= 1.2) ProfitGreen else WarnAmber, Modifier.weight(1f))
            }

            if (syms.size in 2..6) {
                HorizontalDivider()
                Text("Return correlation matrix (lower = better spread of risk)", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                // Header row
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                    Spacer(Modifier.weight(1.2f))
                    syms.forEach { s ->
                        Text(
                            s.take(6),
                            modifier = Modifier.weight(1f),
                            textAlign = TextAlign.Center,
                            fontSize = 10.sp,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
                syms.forEach { rowSym ->
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(4.dp), verticalAlignment = Alignment.CenterVertically) {
                        Text(rowSym.take(6), modifier = Modifier.weight(1.2f), fontSize = 10.sp, fontWeight = FontWeight.Medium)
                        syms.forEach { colSym ->
                            val v = if (rowSym == colSym) 1.0 else (corrLookup[rowSym to colSym] ?: 0.0)
                            val cellColor = when {
                                rowSym == colSym -> MaterialTheme.colorScheme.surfaceContainerHigh
                                abs(v) >= 0.7 -> LossRed.copy(alpha = 0.24f)
                                abs(v) >= 0.4 -> WarnAmber.copy(alpha = 0.18f)
                                else -> ProfitGreen.copy(alpha = 0.18f)
                            }
                            Box(
                                modifier = Modifier
                                    .weight(1f)
                                    .clip(RoundedCornerShape(Radius.chip))
                                    .background(cellColor)
                                    .padding(vertical = 6.dp),
                                contentAlignment = Alignment.Center,
                            ) {
                                Text(
                                    if (rowSym == colSym) "1.0" else formatSignedCorr(v),
                                    fontSize = 10.sp,
                                    fontWeight = FontWeight.SemiBold,
                                )
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun DiagTile(label: String, value: String, color: Color, modifier: Modifier = Modifier) {
    Column(
        modifier = modifier
            .clip(RoundedCornerShape(Radius.control))
            .background(MaterialTheme.colorScheme.surfaceContainerHigh.copy(alpha = 0.65f))
            .padding(horizontal = 10.dp, vertical = 8.dp),
    ) {
        Text(label, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
        Spacer(Modifier.height(2.dp))
        Text(value, style = MaterialTheme.typography.labelLarge, fontWeight = FontWeight.SemiBold, color = color, maxLines = 1)
    }
}

private fun fmt1(v: Double) = String.format(Locale.UK, "%.1f", abs(v))
private fun fmt2(v: Double) = String.format(Locale.UK, "%.2f", v)
private fun signedPct(v: Double): String = when {
    v > 1e-6 -> String.format(Locale.UK, "+%.1f%%", v)
    v < -1e-6 -> String.format(Locale.UK, "$DIAG_MINUS%.1f%%", abs(v))
    else -> "0.0%"
}
private fun formatSignedCorr(v: Double): String = when {
    v > 1e-6 -> String.format(Locale.UK, "+%.2f", v)
    v < -1e-6 -> String.format(Locale.UK, "$DIAG_MINUS%.2f", abs(v))
    else -> "0.00"
}
