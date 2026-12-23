package com.golddesk.mobile.ui

import android.content.Intent
import android.net.Uri
import android.speech.tts.TextToSpeech
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.Checkbox
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.hub.HubSession
import kotlinx.coroutines.launch
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import java.util.Locale

@Composable
fun TrainingScreen(
    hub: HubSession?,
    hubSignedIn: Boolean,
    contentPadding: PaddingValues,
    onSignIn: () -> Unit,
    onInfo: (String) -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var activeTab by remember { mutableStateOf("curriculum") }
    OnPageStart(Screen.Training::class) { activeTab = it }
    var loading by remember { mutableStateOf(true) }
    var error by remember { mutableStateOf<String?>(null) }

    var tracks by remember { mutableStateOf<List<TrainingTrackUi>>(emptyList()) }
    var state by remember { mutableStateOf<TrainingStateUi?>(null) }
    var support by remember { mutableStateOf<List<UkSupportUi>>(emptyList()) }
    var coach by remember { mutableStateOf<TrainingCoachUi?>(null) }

    var selectedTrackId by remember { mutableStateOf("") }
    var selectedLessonIdx by remember { mutableIntStateOf(0) }
    val quizAnswers = remember { mutableStateMapOf<Int, Int>() }
    var quizFeedback by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }

    // Step 0 Safeguarding Gate answers
    var is18 by remember { mutableStateOf(false) }
    var canAfford by remember { mutableStateOf(false) }
    var borrowed by remember { mutableStateOf(false) }
    var distress by remember { mutableStateOf(false) }
    var emotional by remember { mutableStateOf(false) }
    var noGuarantees by remember { mutableStateOf(false) }
    var commitsCap by remember { mutableStateOf(false) }

    // Native Android TextToSpeech Listen Mode
    var ttsReady by remember { mutableStateOf(false) }
    var speaking by remember { mutableStateOf(false) }
    val tts = remember {
        var engine: TextToSpeech? = null
        engine = TextToSpeech(context.applicationContext) { code ->
            if (code == TextToSpeech.SUCCESS) {
                engine?.language = Locale.UK
                ttsReady = true
            }
        }
        engine
    }
    DisposableEffect(Unit) {
        onDispose {
            tts.stop()
            tts.shutdown()
        }
    }

    fun reload() {
        val h = hub
        if (h == null) {
            loading = false
            error = "Connect to your brand hub to load the unified training curriculum."
            return
        }
        scope.launch {
            loading = true
            error = null
            runCatching {
                if (hubSignedIn) {
                    val meRaw = h.client.trainingMeJson()
                    val (tList, st, sup) = TrainingLogic.parseCatalogueAndState(meRaw)
                    tracks = tList
                    state = st
                    support = sup
                    if (selectedTrackId.isBlank() && tList.isNotEmpty()) selectedTrackId = tList.first().id
                    runCatching { TrainingLogic.parseCoach(h.client.trainingCoachJson()) }
                        .onSuccess { coach = it }
                } else {
                    val pubRaw = h.client.trainingCatalogueJson()
                    val (tList, _, sup) = TrainingLogic.parseCatalogueAndState(pubRaw)
                    tracks = tList
                    state = null
                    support = sup
                    coach = null
                    if (selectedTrackId.isBlank() && tList.isNotEmpty()) selectedTrackId = tList.first().id
                }
            }.onFailure { e ->
                error = e.message ?: "Could not load training."
            }
            loading = false
        }
    }

    LaunchedEffect(hub, hubSignedIn) { reload() }

    val riskCleared = state?.riskStatus == "cleared"
    val riskHold = state?.riskStatus == "hold"
    val selectedTrack = tracks.firstOrNull { it.id == selectedTrackId } ?: tracks.firstOrNull()
    val selectedLesson = selectedTrack?.lessons?.getOrNull(selectedLessonIdx) ?: selectedTrack?.lessons?.firstOrNull()

    Column(
        modifier = Modifier
            .fillMaxSize()
            .padding(contentPadding)
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 16.dp, vertical = 12.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Text("EDUCATION ONLY · CAPITAL AT RISK · ADULTS 18+", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.primary)
        Text("Unified Training Platform", style = MaterialTheme.typography.headlineSmall)
        Text(
            "9 risk-first tracks, Step 0 safeguarding, audio lessons, server-graded quizzes, personalised journal coach, and position sizing calculators.",
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )

        // Metrics row
        state?.let { st ->
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Card(Modifier.weight(1f)) {
                    Column(Modifier.padding(10.dp)) {
                        Text("${st.readinessScore}%", style = MaterialTheme.typography.titleMedium)
                        Text("Readiness", style = MaterialTheme.typography.labelSmall)
                    }
                }
                Card(Modifier.weight(1f)) {
                    Column(Modifier.padding(10.dp)) {
                        Text("${st.streakDays}d", style = MaterialTheme.typography.titleMedium)
                        Text("Streak", style = MaterialTheme.typography.labelSmall)
                    }
                }
                Card(Modifier.weight(1f)) {
                    Column(Modifier.padding(10.dp)) {
                        Text(
                            when (st.riskStatus) {
                                "cleared" -> "Cleared"
                                "hold" -> "On Hold"
                                else -> "Step 0"
                            },
                            style = MaterialTheme.typography.titleMedium,
                        )
                        Text("Risk Gate", style = MaterialTheme.typography.labelSmall)
                    }
                }
            }
        }

        // Section tabs
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            FilterChip(selected = activeTab == "curriculum", onClick = { activeTab = "curriculum" }, label = { Text("9 Tracks") })
            FilterChip(selected = activeTab == "tools", onClick = { activeTab = "tools" }, label = { Text("Risk Calc") })
            FilterChip(selected = activeTab == "coach", onClick = { activeTab = "coach" }, label = { Text("Coach") })
        }

        if (!hubSignedIn) {
            Card(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("Sign in to save progress, take graded quizzes, and unlock your Readiness Certificate.", style = MaterialTheme.typography.bodySmall)
                    Button(onClick = onSignIn) { Text("Sign in to your brand account") }
                }
            }
        }

        error?.let {
            Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
        }

        if (loading) {
            Text("Loading training curriculum…", style = MaterialTheme.typography.bodyMedium)
        } else if (activeTab == "tools") {
            NativeRiskCalculatorCard()
        } else if (activeTab == "coach") {
            val c = coach
            if (c == null || c.recommendations.isEmpty()) {
                Card(Modifier.fillMaxWidth()) {
                    Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        Text("Personalised Journal Coach", style = MaterialTheme.typography.titleMedium)
                        Text(
                            "Sign in and sync closed trades to your hub journal. The coach will detect losing UTC hours, early TP exits, and revenge-loss clusters automatically.",
                            style = MaterialTheme.typography.bodySmall,
                        )
                    }
                }
            } else {
                Text("Analysed ${c.tradesAnalysed} closed trades", style = MaterialTheme.typography.labelMedium)
                c.recommendations.forEach { rec ->
                    Card(Modifier.fillMaxWidth()) {
                        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                            Text(rec.title, style = MaterialTheme.typography.titleSmall)
                            Text(rec.detail, style = MaterialTheme.typography.bodySmall)
                            if (rec.trackId.isNotBlank()) {
                                TextButton(onClick = {
                                    selectedTrackId = rec.trackId
                                    selectedLessonIdx = 0
                                    activeTab = "curriculum"
                                }) {
                                    Text("Open prescribed track →")
                                }
                            }
                        }
                    }
                }
            }
        } else {
            // Mandatory Step 0 Safeguarding Gate when signed in and not cleared
            if (hubSignedIn && state != null && !riskCleared) {
                Card(
                    modifier = Modifier.fillMaxWidth(),
                    colors = CardDefaults.cardColors(
                        containerColor = if (riskHold) MaterialTheme.colorScheme.errorContainer else MaterialTheme.colorScheme.surfaceVariant,
                    ),
                ) {
                    Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        Text("Step 0 · Should You Be Trading?", style = MaterialTheme.typography.titleMedium)
                        if (riskHold) {
                            Text(
                                "Your answers indicate circumstances where leveraged trading could cause financial or personal harm. Course progression is paused on a Safeguarding Hold.",
                                style = MaterialTheme.typography.bodySmall,
                            )
                            state?.riskReasons?.forEach { r ->
                                Text("• $r", style = MaterialTheme.typography.bodySmall)
                            }
                            support.forEach { s ->
                                TextButton(onClick = {
                                    runCatching {
                                        context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(s.url)))
                                    }
                                }) {
                                    Text("${s.name} (${s.phone}) — ${s.note}")
                                }
                            }
                        } else {
                            Text("Complete this 60-second check honestly before unlocking lessons & assessments.", style = MaterialTheme.typography.bodySmall)
                        }
                        GateCheck("I confirm I am aged 18 or older.", is18) { is18 = it }
                        GateCheck("Any capital I would risk is strictly discretionary (losing 100% would not affect essentials).", canAfford) { canAfford = it }
                        GateCheck("I plan to fund trading with borrowed money, credit, or loans. (Check only if true)", borrowed) { borrowed = it }
                        GateCheck("I am behind on essential bills or hoping trading fixes urgent debt. (Check only if true)", distress) { distress = it }
                        GateCheck("I am in severe emotional distress or chasing losses right now. (Check only if true)", emotional) { emotional = it }
                        GateCheck("I understand this is educational only, not financial advice.", noGuarantees) { noGuarantees = it }
                        GateCheck("I commit to <= 1% risk per trade & mandatory Stop Losses.", commitsCap) { commitsCap = it }

                        Button(
                            enabled = !busy && hub != null,
                            onClick = {
                                val h = hub ?: return@Button
                                scope.launch {
                                    busy = true
                                    runCatching {
                                        val res = h.client.submitTrainingRiskGate(
                                            buildJsonObject {
                                                put("is_18_or_older", is18)
                                                put("can_afford_loss", canAfford)
                                                put("using_borrowed_money", borrowed)
                                                put("in_financial_distress", distress)
                                                put("trading_under_emotional_distress", emotional)
                                                put("understands_no_guarantees", noGuarantees)
                                                put("commits_to_risk_cap", commitsCap)
                                            },
                                        )
                                        val root = Json.parseToJsonElement(res).jsonObject
                                        root["state"]?.jsonObject?.let { state = TrainingLogic.parseStateObject(it) }
                                        onInfo(if (state?.riskStatus == "cleared") "Step 0 cleared! All tracks unlocked." else "Safeguarding Hold active.")
                                    }.onFailure { error = it.message }
                                    busy = false
                                }
                            },
                        ) {
                            Text(if (busy) "Evaluating…" else "Submit Step 0 Assessment")
                        }
                    }
                }
            }

            // Track selector chips
            Text("9-Track Curriculum", style = MaterialTheme.typography.titleMedium)
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                tracks.forEach { tr ->
                    val doneCount = tr.lessons.count { state?.completedLessons?.contains(it.id) == true }
                    val passed = state?.passedQuizzes?.contains(tr.quizId) == true
                    Card(Modifier.fillMaxWidth()) {
                        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                                Text("TRACK ${tr.number} · ${tr.badge}", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.primary)
                                Text(if (passed) "Quiz Passed ✓" else "$doneCount/${tr.lessons.size} done", style = MaterialTheme.typography.labelSmall)
                            }
                            Text(tr.title, style = MaterialTheme.typography.titleSmall)
                            Text(tr.subtitle, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            OutlinedButton(onClick = {
                                selectedTrackId = tr.id
                                selectedLessonIdx = 0
                                quizAnswers.clear()
                                quizFeedback = null
                            }) {
                                Text(if (selectedTrack?.id == tr.id) "Reading Below" else "Open Track")
                            }
                        }
                    }
                }
            }

            // Selected Track Lesson Reader + Listen Mode + Quiz
            selectedTrack?.let { tr ->
                Card(Modifier.fillMaxWidth()) {
                    Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                        Text("Track ${tr.number}: ${tr.title}", style = MaterialTheme.typography.titleMedium)
                        Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            tr.lessons.forEachIndexed { idx, l ->
                                FilterChip(
                                    selected = idx == selectedLessonIdx,
                                    onClick = { selectedLessonIdx = idx },
                                    label = { Text("L${idx + 1}" + if (state?.completedLessons?.contains(l.id) == true) " ✓" else "") },
                                )
                            }
                        }

                        selectedLesson?.let { lesson ->
                            Text(lesson.title, style = MaterialTheme.typography.titleSmall)
                            Text(lesson.summary, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                OutlinedButton(
                                    enabled = ttsReady,
                                    onClick = {
                                        if (speaking) {
                                            tts.stop()
                                            speaking = false
                                        } else {
                                            tts.speak("${lesson.title}. ${lesson.summary}. ${lesson.body}", TextToSpeech.QUEUE_FLUSH, null, lesson.id)
                                            speaking = true
                                        }
                                    },
                                ) {
                                    Text(if (speaking) "Stop Audio" else "Listen (TTS Audio)")
                                }
                                if (hubSignedIn && hub != null) {
                                    Button(
                                        enabled = !busy && riskCleared,
                                        onClick = {
                                            scope.launch {
                                                busy = true
                                                runCatching {
                                                    val res = hub.client.completeTrainingLesson(lesson.id)
                                                    val root = Json.parseToJsonElement(res).jsonObject
                                                    root["state"]?.jsonObject?.let { state = TrainingLogic.parseStateObject(it) }
                                                    onInfo("Lesson marked complete!")
                                                }.onFailure { error = it.message }
                                                busy = false
                                            }
                                        },
                                    ) {
                                        Text(if (state?.completedLessons?.contains(lesson.id) == true) "Completed ✓" else "Mark Complete")
                                    }
                                }
                            }
                            Text(lesson.body, style = MaterialTheme.typography.bodyMedium)
                            lesson.keyTakeaways.forEach { pt ->
                                Text("• $pt", style = MaterialTheme.typography.bodySmall)
                            }
                        }

                        // Knowledge Check Quiz
                        if (tr.quizQuestions.isNotEmpty()) {
                            Text("Knowledge Check (Pass: ${tr.quizPassPct}%)", style = MaterialTheme.typography.titleSmall)
                            tr.quizQuestions.forEachIndexed { qIdx, q ->
                                Text("Q${qIdx + 1}. ${q.prompt}", style = MaterialTheme.typography.bodyMedium)
                                q.options.forEachIndexed { optIdx, opt ->
                                    Row(verticalAlignment = Alignment.CenterVertically) {
                                        RadioButton(
                                            selected = quizAnswers[qIdx] == optIdx,
                                            onClick = { quizAnswers[qIdx] = optIdx },
                                        )
                                        Text(opt, style = MaterialTheme.typography.bodySmall)
                                    }
                                }
                            }
                            if (hubSignedIn && hub != null) {
                                Button(
                                    enabled = !busy && riskCleared && quizAnswers.size == tr.quizQuestions.size,
                                    onClick = {
                                        scope.launch {
                                            busy = true
                                            runCatching {
                                                val answers = (0 until tr.quizQuestions.size).map { quizAnswers[it] ?: 0 }
                                                val res = hub.client.submitTrainingQuiz(tr.quizId, answers)
                                                val root = Json.parseToJsonElement(res).jsonObject
                                                val score = root["score_pct"]?.jsonPrimitive?.intOrNull ?: 0
                                                val passed = root["passed"]?.jsonPrimitive?.booleanOrNull == true
                                                root["state"]?.jsonObject?.let { state = TrainingLogic.parseStateObject(it) }
                                                quizFeedback = "Score: $score% — ${if (passed) "PASSED!" else "Review and retry."}"
                                                onInfo(quizFeedback ?: "Quiz graded")
                                            }.onFailure { error = it.message }
                                            busy = false
                                        }
                                    },
                                ) {
                                    Text(if (busy) "Grading…" else "Submit Knowledge Check")
                                }
                            }
                            quizFeedback?.let {
                                Text(it, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.primary)
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun GateCheck(label: String, checked: Boolean, onChange: (Boolean) -> Unit) {
    Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.fillMaxWidth()) {
        Checkbox(checked = checked, onCheckedChange = onChange)
        Text(label, style = MaterialTheme.typography.bodySmall)
    }
}

@Composable
private fun NativeRiskCalculatorCard() {
    var balance by remember { mutableStateOf("10000") }
    var riskPct by remember { mutableStateOf("1.0") }
    var entry by remember { mutableStateOf("2650.0") }
    var stop by remember { mutableStateOf("2642.0") }
    var winRate by remember { mutableStateOf("45") }
    var rr by remember { mutableStateOf("2.0") }

    val pos = TrainingLogic.calculatePositionSize(
        balance = balance.toDoubleOrNull() ?: 0.0,
        riskPct = riskPct.toDoubleOrNull() ?: 0.0,
        entryPrice = entry.toDoubleOrNull() ?: 0.0,
        stopPrice = stop.toDoubleOrNull() ?: 0.0,
        contractSize = 100.0,
    )
    val expR = TrainingLogic.calculateExpectancyR(
        winRatePct = winRate.toDoubleOrNull() ?: 0.0,
        rewardToRisk = rr.toDoubleOrNull() ?: 1.0,
    )

    Card(Modifier.fillMaxWidth()) {
        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text("Gold (XAU/USD) Position Sizer & Expectancy", style = MaterialTheme.typography.titleMedium)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(balance, { balance = it }, label = { Text("Balance ($)") }, modifier = Modifier.weight(1f), singleLine = true)
                OutlinedTextField(riskPct, { riskPct = it }, label = { Text("Risk (%)") }, modifier = Modifier.weight(1f), singleLine = true)
            }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(entry, { entry = it }, label = { Text("Entry") }, modifier = Modifier.weight(1f), singleLine = true)
                OutlinedTextField(stop, { stop = it }, label = { Text("Stop Loss") }, modifier = Modifier.weight(1f), singleLine = true)
            }
            Text(
                "Recommended Size: ${"%.2f".format(pos.lots)} lots · Effective Risk: $${"%.2f".format(pos.effectiveRiskMoney)} (${"%.2f".format(pos.effectiveRiskPct)}%)",
                style = MaterialTheme.typography.titleSmall,
                color = MaterialTheme.colorScheme.primary,
            )
            pos.warning?.let { Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall) }

            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(winRate, { winRate = it }, label = { Text("Win Rate %") }, modifier = Modifier.weight(1f), singleLine = true)
                OutlinedTextField(rr, { rr = it }, label = { Text("Reward : Risk") }, modifier = Modifier.weight(1f), singleLine = true)
            }
            Text(
                "Expectancy: ${if (expR >= 0) "+" else ""}${"%.2f".format(expR)}R per trade",
                style = MaterialTheme.typography.bodyMedium,
            )
        }
    }
}
