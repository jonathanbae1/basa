plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
}

android {
    namespace = "dev.basa.android"
    compileSdk {
        version = release(37) { minorApiLevel = 2 }
    }
    ndkVersion = "27.1.12297006"
    defaultConfig {
        applicationId = "dev.basa.android"
        minSdk = 31
        targetSdk = 36
        versionCode = 1
        versionName = "0.1.0"
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        ndk { abiFilters += "arm64-v8a" }
    }
    buildTypes {
        debug { applicationIdSuffix = ".dev" }
    }
    buildFeatures {
        compose = true
        buildConfig = true
    }
    // Everything scripts/build-android.sh makes: the Rust library, its Kotlin bindings and the editor bundle.
    sourceSets["main"].apply {
        kotlin.directories.add("../generated/kotlin")
        jniLibs.directories.add("../generated/jniLibs")
        assets.directories.add("../generated/assets")
        assets.directories.add("../../resources/Fonts")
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
