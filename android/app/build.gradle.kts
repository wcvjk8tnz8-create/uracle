plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "dev.uracle"
    compileSdk = 35

    defaultConfig {
        applicationId = "dev.uracle"
        minSdk = 26
        targetSdk = 35
        versionCode = 1
        versionName = "0.1.0"
        ndk {
            abiFilters += listOf("arm64-v8a", "armeabi-v7a", "x86_64")
        }
    }

    buildTypes {
        debug { isMinifyEnabled = false }
        release { isMinifyEnabled = false }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    kotlinOptions { jvmTarget = "17" }

    sourceSets.getByName("main") {
        jniLibs.srcDirs("src/main/jniLibs")
    }
    packaging {
        jniLibs { useLegacyPackaging = true }
    }
}

dependencies {
    // ExoPlayer plays MP4 *and* MPEG-TS, so downloaded HLS is viewable too.
    implementation("androidx.media3:media3-exoplayer:1.5.1")
    implementation("androidx.media3:media3-ui:1.5.1")
}
