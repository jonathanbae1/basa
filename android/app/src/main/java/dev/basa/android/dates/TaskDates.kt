package dev.basa.android.dates

import dev.basa.android.app.Workspace
import java.time.LocalDate
import java.time.ZoneId
import uniffi.basa_ffi.FfiQuickDue

enum class DateSlot { Due, PageDue, Reminder, Start, End, Property }
data class DateRequest(val slot: DateSlot, val day: String?, val time: String?, val anchorDay: String?, val anchorTime: String?, val reminderMs: Long?, val zone: ZoneId)
data class DatePick(val day: String?, val time: String?, val instantMs: Long?, val durationMinutes: Int?)
suspend fun readPick(workspace: Workspace, request: DateRequest, text: String, nowMs: Long): DatePick? = null
suspend fun quickPick(workspace: Workspace, text: String, nowMs: Long): FfiQuickDue? = null
