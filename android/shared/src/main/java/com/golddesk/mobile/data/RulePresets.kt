package com.golddesk.mobile.data

import kotlinx.serialization.json.JsonObject

/**
 * One ready-made plain-English rule pack (or multi-step chained rule) that non-technical
 * traders can inspect step-by-step and add in one tap. Every rule builds straight through
 * [RuleDraft.toJson] so it is guaranteed to match the engine schema.
 *
 * Educational and testing tools only — never financial advice.
 */
data class RulePack(
    val id: String,
    val title: String,
    val subtitle: String,
    val category: String,
    val enablesNewsOnChart: String? = null, // "high" (red-folder) or "low" (all news)
    val rules: List<RuleDraft>,
) {
    /** Plain-English step lines for visual display in the quick-packs list. */
    fun previewSteps(): List<String> = rules.flatMap { it.previewLinks() }

    /** Engine-ready JSON payloads for every rule in this pack. */
    fun toJsonList(): List<JsonObject> = rules.map { it.toJson() }
}

/** Curated, beginner-friendly non-negotiable packs & escalation chains. */
object RulePresets {
    val ALL: List<RulePack> = listOf(
        RulePack(
            id = "news_red_folder",
            title = "Red-Folder News Shield",
            subtitle = "Blocks entries 30 min either side of high-impact news and shows red-folder lines on your chart.",
            category = "News",
            enablesNewsOnChart = "high",
            rules = listOf(
                RuleDraft(metric = RuleMetric.MinutesToNews, value = "30", action = RuleAction.Refuse),
            ),
        ),
        RulePack(
            id = "news_all",
            title = "All-News Shield",
            subtitle = "Blocks entries 15 min either side of ANY scheduled news (high, medium, or low) and marks them on your chart.",
            category = "News",
            enablesNewsOnChart = "low",
            rules = listOf(
                RuleDraft(metric = RuleMetric.MinutesToAllNews, value = "15", action = RuleAction.Refuse),
            ),
        ),
        RulePack(
            id = "session_open_discipline",
            title = "Skip Session-Open Noise",
            subtitle = "Only trades after the first 15 min of each session open (Asia/London/NY/US Cash) during London & NY hours.",
            category = "Sessions",
            rules = listOf(
                RuleDraft(metric = RuleMetric.SessionOpenWait, value = "15", action = RuleAction.Refuse),
                RuleDraft(
                    metric = RuleMetric.OutsideHours,
                    days = setOf(1, 2, 3, 4, 5),
                    from = "08:00",
                    to = "17:00",
                    zone = RuleZone.London,
                    action = RuleAction.Refuse,
                ),
            ),
        ),
        RulePack(
            id = "chain_loss_escalation",
            title = "3-Step Loss Escalation Chain",
            subtitle = "Chained discipline: 2 losses in a row → pause 60m → 1 more loss → stop for the day → close open trades.",
            category = "Chains",
            rules = listOf(
                RuleDraft(
                    metric = RuleMetric.LossStreak,
                    value = "2",
                    action = RuleAction.Pause,
                    pauseMinutes = "60",
                    steps = listOf(
                        StepDraft(trigger = StepTrigger.MoreLosses, value = "1", action = RuleAction.StopForDay, sameDay = true),
                        StepDraft(trigger = StepTrigger.StraightAfter, value = "", action = RuleAction.CloseTrades, sameDay = false),
                    ),
                ),
            ),
        ),
        RulePack(
            id = "chain_daily_drawdown",
            title = "Daily Drawdown Ladder Chain",
            subtitle = "Chained protection: day down 2% → pause 60m to reset → day down 3% → stop all trading for the day.",
            category = "Chains",
            rules = listOf(
                RuleDraft(
                    metric = RuleMetric.DayPnlPct,
                    value = "2",
                    action = RuleAction.Pause,
                    pauseMinutes = "60",
                    steps = listOf(
                        StepDraft(trigger = StepTrigger.DayDown, value = "3", action = RuleAction.StopForDay, sameDay = false),
                    ),
                ),
            ),
        ),
        RulePack(
            id = "core_capital_guard",
            title = "Core Capital Protection",
            subtitle = "Every trade carries a stop, never widen stops, never add to a loser, max 1% risk per trade.",
            category = "Capital",
            rules = listOf(
                RuleDraft(metric = RuleMetric.HasStop, action = RuleAction.Refuse),
                RuleDraft(metric = RuleMetric.StopFurther, action = RuleAction.Refuse),
                RuleDraft(metric = RuleMetric.AddToLoser, action = RuleAction.Refuse),
                RuleDraft(metric = RuleMetric.RiskPct, value = "1", action = RuleAction.Refuse),
            ),
        ),
        RulePack(
            id = "no_overnight_weekend",
            title = "No Overnight / Weekend Risk",
            subtitle = "Closes open trades by 21:00 UK before daily rollover and keeps accounts flat over weekends.",
            category = "Holding",
            rules = listOf(
                RuleDraft(
                    metric = RuleMetric.HoldingOvernight,
                    from = "00:00",
                    to = "21:00",
                    zone = RuleZone.London,
                    action = RuleAction.CloseTrades,
                ),
                RuleDraft(
                    metric = RuleMetric.HoldingWeekend,
                    from = "00:00",
                    to = "20:30",
                    zone = RuleZone.London,
                    action = RuleAction.CloseTrades,
                ),
            ),
        ),
    )

    /** True if the JSON rule is a news blackout rule; returns desired chart importance ("high" or "low") or null. */
    fun newsImportanceForRule(rule: JsonObject): String? {
        val limit = rule["limit"] as? JsonObject ?: return null
        val metric = (limit["metric"] as? kotlinx.serialization.json.JsonPrimitive)?.content ?: return null
        return when (metric) {
            "minutes_to_all_news" -> "low"
            "minutes_to_news" -> "high"
            else -> null
        }
    }
}
