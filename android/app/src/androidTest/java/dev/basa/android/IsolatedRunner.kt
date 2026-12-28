package dev.basa.android

import android.app.Application
import android.content.Context
import androidx.test.runner.AndroidJUnitRunner
import java.io.File

internal const val ISOLATED_TARGET_PACKAGE = "dev.basa.android.test"
internal const val ISOLATED_RUNNER_PACKAGE = "dev.basa.android.test.runner"

/**
 * Rejects any process whose package or private storage is not the isolated test application's own, so a test run
 * can never open, write or clear the daily `.dev` or release workspace.
 */
internal fun requireIsolatedApplicationContext(context: Context) {
    val packageName = context.packageName
    check(packageName == ISOLATED_TARGET_PACKAGE) {
        "Refusing to run against package $packageName; expected $ISOLATED_TARGET_PACKAGE"
    }
    val info = context.applicationInfo
    check(android.os.Process.myUid() == info.uid) { "This process is not the isolated target's UID" }
    val rawData = info.dataDir ?: error("The target application has no data directory")
    val dataDir = File(rawData).canonicalFile
    check(dataDir.name == ISOLATED_TARGET_PACKAGE && dataDir.path.startsWith("/data/")) {
        "The target data directory is not the isolated package's private directory: $dataDir"
    }
    val filesDir = context.filesDir.canonicalFile
    val expectedFiles = File(dataDir, "files")
    check(filesDir == expectedFiles) { "The target files directory is redirected: $filesDir" }
    val workspace = File(filesDir, "workspace").canonicalFile
    check(workspace.parentFile == filesDir) { "The workspace directory escapes the isolated package: $workspace" }
}

/**
 * Creates the real application only after proving this process is the isolated `.test` target with its own
 * private storage. Runs before Application.onCreate, so no workspace can open under the wrong package.
 */
class IsolatedRunner : AndroidJUnitRunner() {
    override fun newApplication(cl: ClassLoader?, className: String?, context: Context?): Application {
        val appContext = context ?: error("Instrumentation started without a target context")
        requireIsolatedApplicationContext(appContext)
        return super.newApplication(cl, className, appContext)
    }
}
