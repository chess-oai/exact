import org.gradle.api.tasks.PathSensitivity
import org.jetbrains.kotlin.gradle.tasks.KotlinCompile
import org.jetbrains.kotlin.config.KotlinCompilerVersion

plugins { id("com.android.library") }
// Compile the hosted ComposeView regression without transforming the reader's classes.
val composeCompilerForTests = configurations.create("composeCompilerForTests")
tasks.withType<KotlinCompile>().configureEach {
    if (name.contains("UnitTest")) pluginClasspath.from(composeCompilerForTests)
}
// An app's build gives the reader a build directory of its own (`-PcanvasBuildDir`, agent-android.mjs).
providers.gradleProperty("canvasBuildDir").orNull?.let { layout.buildDirectory = file(it) }
// A locked app also verifies the reader's test graph. Include the translation suite in that graph
// when the app binds it, and always in the standalone reader tests.
val translationLibraries = listOf("com.google.mlkit:translate:17.0.3", "com.google.mlkit:language-id:17.0.6")
val testTranslation = !providers.gradleProperty("mavenLock").isPresent ||
    providers.gradleProperty("maven").orNull.orEmpty().split(',').containsAll(translationLibraries)
// Sign-in's Google option library, likewise.
val signInLibraries = listOf("com.google.android.libraries.identity.googleid:googleid:1.1.1")
val testSignIn = !providers.gradleProperty("mavenLock").isPresent ||
    providers.gradleProperty("maven").orNull.orEmpty().split(',').containsAll(signInLibraries)
android {
    namespace = "dev.exact.canvas"
    compileSdk { version = release(37) { minorApiLevel = 2 } }
    defaultConfig { minSdk = 29; consumerProguardFiles("proguard-rules.pro") }
    compileOptions { sourceCompatibility = JavaVersion.VERSION_17; targetCompatibility = JavaVersion.VERSION_17 }
    // Package tests and the shell's Compose pickers compile here; the reader links none of them.
    sourceSets {
        getByName("main").kotlin.directories.add("../../../vendor/ibex/crates/ibex2/android")
        getByName("test").kotlin.directories.addAll(listOf(
            "../app/src/compose/java",
            "../../../packages/age-range/android", "../../../packages/age-range/test",
            "../../../packages/store-update/android", "../../../packages/store-update/test",
            "../../../packages/barcode-detection/android", "../../../packages/barcode-detection/test",
            "../../../packages/alarms/android", "../../../packages/alarms/test",
            "../../../packages/background/android", "../../../packages/background/test",
            "../../../packages/background-transfer/android", "../../../packages/background-transfer/test/android",
            "../../../packages/browser-automation/android", "../../../packages/browser-automation/test",
            "../../../packages/calendar/android", "../../../packages/calendar/test",
            "../../../packages/calls/android", "../../../packages/calls/android-push", "../../../packages/calls/test",
            "../../../packages/camera/android", "../../../packages/camera/test",
            "../../../packages/fixtures/camera-calibration/android", "../../../packages/fixtures/camera-calibration/test",
            "../../../packages/clipboard/android", "../../../packages/clipboard/test",
            "../../../packages/contacts/android", "../../../packages/contacts/test",
            "../../../packages/device/android", "../../../packages/device/test",
            "../../../packages/gamepad/android", "../../../packages/gamepad/test",
            "../../../packages/face-detection/android", "../../../packages/face-detection/test",
            "../../../packages/geofencing/android", "../../../packages/geofencing/test",
            "../../../packages/geocoding/android", "../../../packages/geocoding/test",
            "../../../packages/geolocation/android", "../../../packages/geolocation/test",
            "../../../packages/text-detection/android", "../../../packages/text-detection/test",
            "../../../packages/language-model/android", "../../../packages/language-model/test",
            "../../../packages/maps/android", "../../../packages/maps/test",
            "../../../packages/media-capture/android", "../../../packages/media-capture/test",
            "../../../packages/motion/android", "../../../packages/motion/test",
            "../../../packages/local-auth/android", "../../../packages/local-auth/test",
            "../../../packages/local-network/android", "../../../packages/local-network/test",
            "../../../packages/passkeys/android", "../../../packages/passkeys/test",
            "../../../packages/nfc/android", "../../../packages/nfc/test",
            "../../../packages/notifications/android", "../../../packages/notifications/test",
            "../../../packages/payments/android", "../../../packages/payments/test",
            "../../../packages/photos/android", "../../../packages/photos/test",
            "../../../packages/push/android", "../../../packages/push/test/android",
            "../../../packages/recording/android", "../../../packages/recording/test",
            "../../../packages/speech-recognition/android", "../../../packages/speech-recognition/test",
            "../../../packages/speech-synthesis/android", "../../../packages/speech-synthesis/test",
        ))
        if (testTranslation) getByName("test").kotlin.directories.addAll(listOf(
            "../../../packages/translation/android", "../../../packages/translation/test",
        ))
        if (testSignIn) getByName("test").kotlin.directories.addAll(listOf(
            "../../../packages/sign-in/android", "../../../packages/sign-in/test/android",
        ))
    }
    // Robolectric keeps a sandbox per SDK level and shadow set, and its native graphics
    // runtime (`libnativeruntime`) holds permanent JNI global refs to loaded classes in
    // each `SdkSandboxClassLoader`, preventing evicted sandboxes from unloading. Recycle
    // the worker JVM every 20 test classes so heap and Metaspace stay bounded inside 1 GB
    // across the full suite.
    testOptions {
        unitTests.isIncludeAndroidResources = true
        unitTests.all {
            it.maxHeapSize = "1g"
            it.forkEvery = 20L
            // Files outside this module read by unit tests: invalidate Gradle's cache when any changes.
            it.inputs.files(
                "../../painted/src/presenter/requests.rs",
                "../../painted/tests/fonts/Inter-Regular.ttf",
                "../../../plan/src/drag_html/cases.json",
                "../../../scripts/fixtures/space.web.png",
                "../../../scripts/fixtures/picker/every-tag.jpg",
                "../../../scripts/fixtures/picker/oriented-gps.jpg",
                "../../../apps/canvas-gallery/assets/ExposureSansOriginal03-Regular.ttf",
                "../../../apps/motion-gallery/assets/spin.gif",
                "../../../host/apple/tests/ExactKitTests/ColorFixtures/p3-orient6.jpg",
                "../../../host/apple/tests/ExactKitTests/ColorFixtures/p3-16bit-ramp.png",
                "../../../packages/camera/fixture/clip.mp4",
                "../../../packages/clipboard/exact.json",
                "../../../packages/clipboard/test/html-vectors.json",
                "../../../packages/clipboard/test/ipv6-hosts.json",
                "../../../vendor/ibex/crates/ibex2/src/transport/testdata/distrusted/trusted-leaf.der",
            ).withPropertyName("externalTestInputs").withPathSensitivity(PathSensitivity.RELATIVE)
        }
    }
}

dependencies {
    composeCompilerForTests("org.jetbrains.kotlin:kotlin-compose-compiler-plugin-embeddable:${KotlinCompilerVersion.VERSION}")
    testImplementation(platform(libs.compose.bom))
    testImplementation(libs.compose.material3)
    testImplementation("androidx.activity:activity-compose:1.9.0")
    testImplementation(libs.compose.test.junit4)
    testImplementation("androidx.core:core:1.16.0")
    testImplementation("com.google.firebase:firebase-messaging:26.0.1")
    testImplementation("com.google.android.gms:play-services-base:18.9.0")
    implementation("androidx.browser:browser:1.9.0")
    implementation("androidx.activity:activity:1.9.0")
    implementation("androidx.window:window:1.5.0")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.9.0")
    implementation("androidx.webkit:webkit:1.16.0")
    testImplementation("com.google.android.play:age-signals:0.0.4")
    testImplementation("com.google.android.play:app-update:2.1.0")
    testImplementation("com.google.mlkit:face-detection:16.1.7")
    testImplementation("com.google.mlkit:text-recognition:16.0.1")
    if (testTranslation) translationLibraries.forEach { testImplementation(it) }
    if (testSignIn) signInLibraries.forEach { testImplementation(it) }
    testImplementation("com.google.mlkit:barcode-scanning:17.3.0")
    testImplementation("com.google.mlkit:genai-prompt:1.0.0-beta4")
    testImplementation("junit:junit:4.13.2")
    testImplementation("androidx.work:work-testing:2.12.0")
    testImplementation("androidx.room:room-runtime:2.7.0")
    testImplementation("com.google.android.gms:play-services-maps:20.1.0")
    testImplementation(libs.robolectric)
    testImplementation("androidx.camera:camera-camera2:1.6.2")
    testImplementation("androidx.camera:camera-lifecycle:1.6.2")
    testImplementation("androidx.camera:camera-view:1.6.2")
    testImplementation("androidx.camera:camera-video:1.6.2")
    testImplementation("androidx.lifecycle:lifecycle-runtime:2.9.4")
    testImplementation("androidx.credentials:credentials:1.6.0")
    testImplementation("com.google.android.gms:play-services-wallet:20.0.0")
    testImplementation("com.google.android.gms:play-services-location:21.4.0")
    testImplementation("androidx.core:core-telecom:1.0.1")
    testImplementation("org.jetbrains.kotlinx:kotlinx-coroutines-core:1.8.1")
}
