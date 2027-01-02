import com.android.build.api.variant.FilterConfiguration.FilterType.ABI
import java.util.zip.ZipFile

plugins {
    id("com.android.application") version "8.12.0"
    id("org.jetbrains.kotlin.android") version "2.1.20"
    id("org.jetbrains.kotlin.plugin.compose") version "2.1.20"
}

// Preserve the verifier's CA revocation-list policy. Only local preview/debug
// variants additionally allow the same adb-reverse loopback URLs as the Rust SDK.
val verifierAar by configurations.creating { isTransitive = false }
dependencies { verifierAar("org.rustls:rustls-platform-verifier:0.2.0@aar") }
val loopbackResources = layout.buildDirectory.dir("generated/loopback/res")
val generateLoopbackPolicy = tasks.register("generateLoopbackPolicy") {
    inputs.files(verifierAar)
    outputs.dir(loopbackResources)
    doLast {
        val xml = ZipFile(verifierAar.singleFile).use { zip ->
            zip.getInputStream(zip.getEntry("res/xml/network_security_config.xml")).bufferedReader().use { it.readText() }
        }
        val output = loopbackResources.get().file("xml/network_security_config.xml").asFile
        output.parentFile.mkdirs()
        output.writeText(xml.replace("</network-security-config>", """
            <domain-config cleartextTrafficPermitted="true">
                <domain includeSubdomains="false">127.0.0.1</domain>
                <domain includeSubdomains="false">localhost</domain>
            </domain-config>
            </network-security-config>""".trimIndent()))
    }
}

val abis = listOf("arm64-v8a", "x86_64")
// One APK per processor, for the F-Droid repository (scripts/fdroid-repo.sh).
val splitApks = providers.gradleProperty("splitApks").isPresent

android {
    namespace = "chat.untethered.android"
    compileSdk = 35
    defaultConfig {
        applicationId = "io.github.koalexbear.yapwing"
        manifestPlaceholders["label"] = "@string/app_name"
        minSdk = 28
        targetSdk = 35
        versionCode = 25
        versionName = "0.1-dev.25"
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        if (!splitApks) ndk { abiFilters += abis }
    }
    if (splitApks) splits.abi {
        isEnable = true
        reset()
        include(*abis.toTypedArray())
    }
    val signingStore = providers.environmentVariable("UNTETHERED_ANDROID_KEYSTORE").orNull
    val distributionKey = signingStore?.let {
        signingConfigs.create("distribution") {
            storeFile = file(it)
            storePassword = providers.environmentVariable("UNTETHERED_ANDROID_STORE_PASSWORD").get()
            keyAlias = providers.environmentVariable("UNTETHERED_ANDROID_KEY_ALIAS").get()
            keyPassword = providers.environmentVariable("UNTETHERED_ANDROID_KEY_PASSWORD").get()
        }
    }
    buildTypes {
        getByName("release") {
            signingConfig = distributionKey
            isMinifyEnabled = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "matrix-ffi.pro")
        }
        // Sideloadable and update-compatible with earlier prototypes, but runs optimized Compose.
        create("preview") {
            initWith(getByName("release"))
            signingConfig = signingConfigs.getByName("debug")
            matchingFallbacks += "release"
        }
    }
    buildFeatures { compose = true; buildConfig = true }
    for (variant in listOf("debug", "preview")) {
        buildTypes.getByName(variant).manifestPlaceholders["label"] = "Yapwing Preview"
        sourceSets.getByName(variant).res.srcDir(files(loopbackResources).builtBy(generateLoopbackPolicy))
        val capitalized = variant.replaceFirstChar(Char::uppercase)
        tasks.matching { it.name == "pre${capitalized}Build" }.configureEach { dependsOn(generateLoopbackPolicy) }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    kotlinOptions { jvmTarget = "17" }
}

androidComponents.onVariants { variant ->
    // Local builds keep the ID they always had: they update existing installs, beside a release.
    if (variant.buildType != "release") variant.applicationId.set("chat.untethered.android")
    // F-Droid wants each APK of a version to have its own code, ordered by processor.
    for (output in variant.outputs) {
        val abi = output.filters.find { it.filterType == ABI }?.identifier ?: continue
        output.versionCode.set(output.versionCode.get() * 10 + if (abi == "arm64-v8a") 1 else 2)
    }
}

dependencies {
    implementation("androidx.activity:activity-compose:1.10.1")
    implementation("androidx.compose.material3:material3:1.3.2")
    implementation("androidx.lifecycle:lifecycle-viewmodel-ktx:2.8.7")
    implementation("androidx.work:work-runtime-ktx:2.10.1")
    implementation("org.matrix.rustcomponents:sdk-android:26.11.17")
    implementation("io.livekit:livekit-android:2.31.0")
    implementation("com.squareup.okhttp3:okhttp:4.12.0")
    implementation("org.jetbrains.kotlinx:kotlinx-serialization-json:1.8.1")
    implementation("com.google.protobuf:protobuf-javalite:3.25.9")
    // JVM half of the Android TLS verifier linked into this Matrix SDK's native library.
    implementation("org.rustls:rustls-platform-verifier:0.2.0")
    implementation("org.unifiedpush.android:connector:3.3.6") {
        // Desktop Tink brings full-runtime Timestamp; LiveKit's generated messages need the lite version.
        exclude(group = "com.google.crypto.tink", module = "tink")
    }
    implementation("com.google.crypto.tink:tink-android:1.24.0")
    implementation("org.jsoup:jsoup:1.21.2")
    implementation("androidx.media3:media3-exoplayer:1.6.1")
    implementation("androidx.media3:media3-ui:1.6.1")
    implementation("com.github.bumptech.glide:gifdecoder:4.16.0")
    implementation("com.squareup:gifencoder:0.10.1")
    testImplementation("junit:junit:4.13.2")
    androidTestImplementation("androidx.test:runner:1.6.2")
    androidTestImplementation("androidx.test.ext:junit:1.2.1")
}
