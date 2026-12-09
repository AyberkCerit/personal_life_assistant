// M0 Task 0.6: the smallest app that runs llama-server from nativeLibraryDir under a dataSync
// foreground service and under WorkManager, and records latency, RSS, thermal headroom and cpuset.
plugins {
    id("com.android.application")
}

android {
    namespace = "dev.ayberkcerit.plaspike"
    compileSdk = 36
    defaultConfig {
        applicationId = "dev.ayberkcerit.plaspike"
        minSdk = 30
        targetSdk = 36
        versionCode = 1
        versionName = "0.0.1-spike"
        ndk { abiFilters += "arm64-v8a" }
    }
    // The server binary must exist on disk to be exec'd (spec §7.2, A path).
    packaging { jniLibs { useLegacyPackaging = true } }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

dependencies {
    implementation("androidx.work:work-runtime:2.12.0")
}
