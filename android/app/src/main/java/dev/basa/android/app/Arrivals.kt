package dev.basa.android.app

import android.content.Context
import android.content.Intent
import android.net.Uri
import dev.basa.android.R
import dev.basa.android.capture.CaptureQueue
import dev.basa.android.shell.Route
import dev.basa.android.shell.Sheet
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import uniffi.basa_ffi.VaultException

private const val EXTRA_CAPTURE_TASK = "dev.basa.android.extra.CAPTURE_TASK"
private val pageIdPattern = Regex("[A-Za-z0-9_-]{1,64}")
private val workspaceIdPattern = Regex("[A-Za-z0-9_-]{1,64}")

private fun validPageId(id: String): Boolean = pageIdPattern.matches(id)
private fun validWorkspaceId(id: String): Boolean = workspaceIdPattern.matches(id)

fun handleArrival(intent: Intent, workspace: Workspace) {
    val action = intent.action ?: return
    val data = intent.data
    if (action == Intent.ACTION_VIEW) {
        if (data == null || data.scheme != "basa") return
        if (data.userInfo != null || data.port != -1) return
        if (!data.query.isNullOrEmpty()) return
        when (data.host) {
            "capture" -> {
                if (!data.path.isNullOrEmpty()) return
                val task = intent.getBooleanExtra(EXTRA_CAPTURE_TASK, false)
                workspace.navigator.arrive {
                    try {
                        workspace.navigator.show(Sheet.Capture(CaptureQueue.begin(task)))
                    } catch (error: CancellationException) {
                        throw error
                    } catch (error: Throwable) {
                        workspace.report(error)
                    }
                }
            }
            "page" -> {
                val segments = data.pathSegments
                val pageId = segments?.singleOrNull() ?: return
                if (!validPageId(pageId)) return
                val anchor = data.fragment?.takeIf { it.isNotEmpty() }
                workspace.navigator.arrive {
                    if (workspace.page(pageId) == null) {
                        workspace.report(VaultException.PageNotFound(pageId))
                    } else {
                        workspace.navigator.open(pageId, anchor = anchor)
                    }
                }
            }
            else -> return
        }
        return
    }
    val application = workspace.application
    if (action == "${application.packageName}.OPEN_MEETING") {
        val segments = data?.pathSegments ?: return
        if (data.scheme != "basa" || data.host != "workspace" || data.userInfo != null || data.port != -1) return
        if (segments.size != 2 || segments[1] != "meeting") return
        val workspaceId = segments[0]
        if (!validWorkspaceId(workspaceId)) return
        if (workspaceId != workspace.workspaceId) {
            workspace.report(IllegalStateException(application.getString(R.string.foundation_workspace_switch_confirm)))
            return
        }
        workspace.navigator.arrive {
            if (workspace.meetings.isActive) {
                workspace.navigator.show(Sheet.Meeting)
            } else {
                workspace.navigator.go(Route.Meetings)
            }
        }
        return
    }
    if (action == "${application.packageName}.OPEN_REMINDER") {
        val segments = data?.pathSegments ?: return
        if (data.scheme != "basa" || data.host != "workspace" || data.userInfo != null || data.port != -1) return
        if (segments.size != 3 || segments[1] != "reminder") return
        val workspaceId = segments[0]
        val token = segments[2]
        if (!validWorkspaceId(workspaceId) || token.isEmpty()) return
        if (workspaceId != workspace.workspaceId) {
            workspace.report(IllegalStateException(application.getString(R.string.foundation_workspace_switch_confirm)))
            return
        }
        workspace.navigator.arrive {
            workspace.scope.launch {
                try {
                    workspace.reminders.open(intent, workspace.navigator)
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    workspace.report(error)
                }
            }
        }
    }
}

fun captureIntent(context: Context, task: Boolean = false): Intent =
    Intent(Intent.ACTION_VIEW, Uri.parse("basa://capture")).apply {
        setClass(context, MainActivity::class.java)
        addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)
        if (task) putExtra(EXTRA_CAPTURE_TASK, true)
    }

fun pageIntent(context: Context, pageId: String): Intent {
    require(validPageId(pageId)) { "Invalid page id" }
    val uri = Uri.Builder().scheme("basa").authority("page").appendPath(pageId).build()
    return Intent(Intent.ACTION_VIEW, uri).apply {
        setClass(context, MainActivity::class.java)
        addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)
    }
}

fun meetingIntent(context: Context, workspaceId: String): Intent {
    require(validWorkspaceId(workspaceId)) { "Invalid workspace id" }
    val uri = Uri.Builder().scheme("basa").authority("workspace").appendPath(workspaceId).appendPath("meeting").build()
    return Intent("${context.packageName}.OPEN_MEETING", uri).apply {
        setClass(context, MainActivity::class.java)
        addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)
    }
}

fun reminderIntent(context: Context, workspaceId: String, token: String): Intent {
    require(validWorkspaceId(workspaceId)) { "Invalid workspace id" }
    require(token.isNotEmpty()) { "Missing reminder token" }
    val uri = Uri.Builder()
        .scheme("basa")
        .authority("workspace")
        .appendPath(workspaceId)
        .appendPath("reminder")
        .appendPath(token)
        .build()
    return Intent("${context.packageName}.OPEN_REMINDER", uri).apply {
        setClass(context, MainActivity::class.java)
        addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)
    }
}
