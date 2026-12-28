import org.gradle.api.DefaultTask
import org.gradle.api.file.ConfigurableFileCollection
import org.gradle.api.file.RegularFileProperty
import org.gradle.api.provider.ListProperty
import org.gradle.api.tasks.Input
import org.gradle.api.tasks.InputFile
import org.gradle.api.tasks.InputFiles
import org.gradle.api.tasks.OutputFile
import org.gradle.api.tasks.PathSensitive
import org.gradle.api.tasks.PathSensitivity
import org.gradle.api.tasks.TaskAction
import org.gradle.process.ExecOperations
import javax.inject.Inject

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
}

abstract class GenerateNotices : DefaultTask() {
    @get:Input abstract val coordinates: ListProperty<String>
    @get:InputFiles @get:PathSensitive(PathSensitivity.RELATIVE) abstract val sources: ConfigurableFileCollection
    @get:OutputFile abstract val outputFile: RegularFileProperty
    @get:InputFile @get:PathSensitive(PathSensitivity.RELATIVE) abstract val scriptFile: RegularFileProperty
    @get:Inject abstract val execOperations: ExecOperations

    @TaskAction fun generate() {
        val args = mutableListOf(scriptFile.get().asFile.absolutePath, "--output", outputFile.get().asFile.absolutePath)
        coordinates.get().forEach {
            args += "--android-artifact"
            args += it
        }
        execOperations.exec { commandLine(args) }
    }
}

// The app version follows the workspace package version in the root Cargo.toml.
val repoRoot = rootProject.layout.projectDirectory.dir("..")
val workspaceVersion = providers.fileContents(repoRoot.file("Cargo.toml")).asText.map { toml ->
    var inPackage = false
    var found: String? = null
    for (raw in toml.lineSequence()) {
        val line = raw.substringBefore('#').trim()
        if (line.startsWith("[") && line.endsWith("]")) {
            inPackage = line == "[workspace.package]"
        } else if (inPackage && line.startsWith("version")) {
            found = Regex("""version\s*=\s*"([^"]+)"""").find(line)?.groupValues?.get(1)
            if (found != null) break
        }
    }
    found ?: error("Cargo.toml has no [workspace.package] version")
}.get()

android {
    namespace = "dev.basa.android"
    compileSdk {
        version = release(37) { minorApiLevel = 2 }
    }
    ndkVersion = "27.1.12297006"
    testBuildType = "isolated"
    testNamespace = "dev.basa.android.instrumentation"
    defaultConfig {
        applicationId = "dev.basa.android"
        minSdk = 31
        targetSdk = 36
        versionCode = 2 // Independent and monotonic; increment for each published build.
        versionName = workspaceVersion
        testInstrumentationRunner = "dev.basa.android.IsolatedRunner"
        testApplicationId = "dev.basa.android.test.runner"
        manifestPlaceholders["appLabel"] = "@string/foundation_app_name"
        ndk { abiFilters += "arm64-v8a" }
        // Native speech engine runs optimized in every build type; the arm64 v8.2 kernels are guarded at runtime.
        externalNativeBuild {
            cmake {
                arguments += listOf(
                    "-DCMAKE_C_FLAGS=-O3 -DNDEBUG",
                    "-DCMAKE_CXX_FLAGS=-O3 -DNDEBUG",
                    "-DGGML_CPU_ARM_ARCH=armv8.2-a+dotprod+fp16",
                )
            }
        }
    }
    buildTypes {
        debug { applicationIdSuffix = ".dev" }
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
        }
        // Test applications install beside the daily packages and never share their data.
        create("isolated") {
            initWith(getByName("debug"))
            applicationIdSuffix = ".test"
            manifestPlaceholders["appLabel"] = "@string/finish_test_app"
        }
        create("collect") {
            initWith(getByName("release"))
            applicationIdSuffix = ".test.collect"
            isDebuggable = false
            isMinifyEnabled = false
            isShrinkResources = false
            signingConfig = signingConfigs.getByName("debug")
            manifestPlaceholders["appLabel"] = "@string/finish_collect_app"
        }
        create("benchmark") {
            initWith(getByName("release"))
            applicationIdSuffix = ".test.benchmark"
            isDebuggable = false
            signingConfig = signingConfigs.getByName("debug")
            manifestPlaceholders["appLabel"] = "@string/finish_benchmark_app"
        }
        // Optimized build installed over the debug package: same id and debug key, keeps its data.
        create("preview") {
            initWith(getByName("release"))
            isDebuggable = false
            applicationIdSuffix = ".dev"
            signingConfig = signingConfigs.getByName("debug")
            manifestPlaceholders["appLabel"] = "@string/finish_preview_app"
            matchingFallbacks += listOf("release")
        }
    }
    buildFeatures {
        compose = true
        buildConfig = true
    }
    lint {
        lintConfig = file("lint.xml")
    }
    // Everything scripts/build-android.sh makes: the Rust library, its Kotlin bindings and the editor bundle.
    sourceSets["main"].apply {
        kotlin.directories.add("../generated/kotlin")
        jniLibs.directories.add("../generated/jniLibs")
        assets.directories.add("../generated/assets")
        assets.directories.add("../../resources/Fonts")
        // Theme JSON files sit at the asset root for the theme library.
        assets.directories.add("../../resources/Themes")
    }
    // Meetings speech engine: static whisper.cpp and ggml linked into one arm64 JNI library.
    externalNativeBuild {
        cmake {
            path = file("src/main/cpp/CMakeLists.txt")
            version = "3.22.1"
        }
    }
}

dependencies {
    implementation(platform("androidx.compose:compose-bom:2026.12.00"))
    implementation("androidx.compose.foundation:foundation")
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.activity:activity-compose:1.13.1")
    implementation("androidx.appcompat:appcompat:1.7.1")
    implementation("androidx.core:core-ktx:1.18.0")
    implementation("androidx.work:work-runtime:2.10.1")
    implementation("androidx.datastore:datastore-preferences:1.2.0")
    implementation("androidx.webkit:webkit:1.18.0")
    implementation("net.java.dev.jna:jna:5.19.1@aar")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.11.0")
    testImplementation("junit:junit:4.13.2")
    testImplementation("org.json:json:20240303")
    androidTestImplementation("androidx.test:runner:1.7.0")
    androidTestImplementation("androidx.test:core:1.7.0")
    androidTestImplementation("androidx.test.ext:junit:1.3.0")
    androidTestImplementation("androidx.test.uiautomator:uiautomator:2.4.0")
}

// Generates the bundled license notices from the locked dependencies before assets merge.
val releaseRuntimeArtifacts = providers.provider {
    configurations.getByName("releaseRuntimeClasspath").resolvedConfiguration.resolvedArtifacts
        .map { "${it.moduleVersion.id.group}:${it.moduleVersion.id.name}:${it.moduleVersion.id.version}" }
        .distinct()
        .sorted()
}
val generateAndroidNotices = tasks.register<GenerateNotices>("generateAndroidNotices") {
    coordinates.set(releaseRuntimeArtifacts)
    scriptFile.set(rootProject.layout.projectDirectory.file("../scripts/android-notices.py"))
    outputFile.set(layout.projectDirectory.file("../generated/assets/legal/NOTICE.txt"))
    sources.from(
        repoRoot.file("LICENSE"),
        repoRoot.file("NOTICE"),
        repoRoot.file("Cargo.toml"),
        repoRoot.file("Cargo.lock"),
        repoRoot.file("editor/package-lock.json"),
        repoRoot.dir("editor/public/licenses"),
        repoRoot.dir("android/notices"),
        repoRoot.dir("resources/Fonts"),
        repoRoot.dir("resources/Themes"),
    )
}
tasks.configureEach {
    if (name == "preBuild" || (name.startsWith("merge") && name.endsWith("Assets"))) {
        dependsOn(generateAndroidNotices)
    }
}

// Starter catalog assets: copy the Starters folder into the APK as assets/Starters/.
abstract class SyncStarterAssets : DefaultTask() {
    @get:InputDirectory
    @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val sourceDir: DirectoryProperty

    @get:OutputDirectory
    abstract val outputDir: DirectoryProperty

    @TaskAction
    fun sync() {
        val source = sourceDir.get().asFile
        val out = outputDir.get().asFile
        out.deleteRecursively()
        source.copyRecursively(out.resolve("Starters"), overwrite = true)
    }
}

androidComponents {
    onVariants { variant ->
        val taskName = "sync${variant.name.replaceFirstChar { it.uppercase() }}Starters"
        val syncStarters = tasks.register<SyncStarterAssets>(taskName) {
            sourceDir.set(layout.projectDirectory.dir("../../resources/Starters"))
        }
        variant.sources.assets?.addGeneratedSourceDirectory(syncStarters, SyncStarterAssets::outputDir)
    }
}
