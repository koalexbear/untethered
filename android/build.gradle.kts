plugins {
    id("com.android.application") version "8.12.0"
    id("org.jetbrains.kotlin.android") version "2.1.20"
    id("org.jetbrains.kotlin.plugin.compose") version "2.1.20"
}

android {
    namespace = "chat.untethered.android"
    compileSdk = 35
    defaultConfig {
        applicationId = "chat.untethered.android"
        minSdk = 28
        targetSdk = 35
        versionCode = 9
        versionName = "0.1-dev.9"
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        ndk { abiFilters += listOf("arm64-v8a", "x86_64") }
    }
    buildTypes {
        // Sideloadable and update-compatible with earlier prototypes, but runs optimized Compose.
        create("preview") {
            initWith(getByName("release"))
            signingConfig = signingConfigs.getByName("debug")
            matchingFallbacks += "release"
            isMinifyEnabled = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "matrix-ffi.pro")
        }
    }
    buildFeatures { compose = true; buildConfig = true }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    kotlinOptions { jvmTarget = "17" }
}

dependencies {
    implementation("androidx.activity:activity-compose:1.10.1")
    implementation("androidx.compose.material3:material3:1.3.2")
    implementation("androidx.lifecycle:lifecycle-viewmodel-ktx:2.8.7")
    implementation("androidx.work:work-runtime-ktx:2.10.1")
    implementation("org.matrix.rustcomponents:sdk-android:26.11.17")
    // JVM half of the Android TLS verifier linked into this Matrix SDK's native library.
    implementation("org.rustls:rustls-platform-verifier:0.2.0")
    implementation("org.unifiedpush.android:connector:3.3.6")
    implementation("org.jsoup:jsoup:1.21.2")
    androidTestImplementation("androidx.test:runner:1.6.2")
    androidTestImplementation("androidx.test.ext:junit:1.2.1")
}
