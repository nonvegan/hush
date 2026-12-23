plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
    id("io.github.takahirom.roborazzi")
}

android {
    namespace = "hush"
    compileSdk = 37
    defaultConfig {
        applicationId = "io.github.nonvegan.hush"
        minSdk = 26
        targetSdk = 36
        versionCode = 1
        versionName = "0.1.0"
        ndk { abiFilters += "arm64-v8a" }
    }
    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "rules.pro")
            // For trying it out. A store needs a key of its own.
            signingConfig = signingConfigs.getByName("debug")
        }
    }
    buildFeatures { compose = true }
    sourceSets.getByName("main") {
        kotlin.directories += "build/core/kotlin"
        jniLibs.directories += "build/core/jni"
    }
    testOptions.unitTests {
        isIncludeAndroidResources = true
        all {
            it.systemProperty("jna.library.path", file("build/core/mock").path)
            it.systemProperty("robolectric.graphicsMode", "NATIVE")
            it.systemProperty("roborazzi.test.record", "true")
            it.maxHeapSize = "1536m"
        }
    }
    packaging.resources.excludes += "/META-INF/{AL2.0,LGPL2.1}"
}

/** Builds the Rust part. Cargo itself finds out whether there is anything to do. */
abstract class Core : Exec() {
    init {
        workingDir = project.rootDir
        outputs.upToDateWhen { false }
    }
}
val coreMock = tasks.register<Core>("coreMock") { commandLine("./core.sh", "mock") }
val corePhone = tasks.register<Core>("corePhone") {
    commandLine("./core.sh")
    mustRunAfter(coreMock)
}
tasks.named("preBuild") { dependsOn(coreMock) }
tasks.configureEach {
    if (name.startsWith("merge") && name.endsWith("JniLibFolders")) dependsOn(corePhone)
}

dependencies {
    implementation(platform("androidx.compose:compose-bom:2026.09.00"))
    implementation("androidx.compose.material3:material3")
    implementation("androidx.activity:activity-compose:1.13.1")
    implementation("androidx.lifecycle:lifecycle-viewmodel-compose:2.11.1")
    implementation("net.java.dev.jna:jna:5.19.1@aar")

    testImplementation(platform("androidx.compose:compose-bom:2026.09.00"))
    testImplementation("junit:junit:4.13.2")
    testImplementation("net.java.dev.jna:jna:5.19.1")
    testImplementation("org.robolectric:robolectric:4.18.1")
    testImplementation("androidx.compose.ui:ui-test-junit4")
    testImplementation("io.github.takahirom.roborazzi:roborazzi:1.83.0")
    testImplementation("io.github.takahirom.roborazzi:roborazzi-compose:1.83.0")
    debugImplementation("androidx.compose.ui:ui-test-manifest")
}
