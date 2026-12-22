plugins {
    id("com.android.application")
}

android {
    namespace = "com.watchkitty.app"
    compileSdk = 35

    defaultConfig {
        applicationId = "com.watchkitty.app"
        // API 21 (Android 5.0 Lollipop) supports very old 32-bit phones & TV boxes
        // through modern Android 15/16 devices.
        minSdk = 21
        targetSdk = 35
        versionCode = 3
        versionName = "0.3.0"
    }

    flavorDimensions += "form"
    productFlavors {
        create("phone") {
            dimension = "form"
            buildConfigField("boolean", "FORCE_TV_MODE", "false")
        }
        create("tv") {
            dimension = "form"
            applicationIdSuffix = ".tv"
            versionNameSuffix = "-tv"
            buildConfigField("boolean", "FORCE_TV_MODE", "true")
            ndk {
                abiFilters += listOf("armeabi-v7a", "arm64-v8a", "x86_64")
            }
        }
    }

    splits {
        abi {
            isEnable = true
            reset()
            include("armeabi-v7a", "arm64-v8a", "x86_64")
            isUniversalApk = true
        }
    }

    buildFeatures {
        buildConfig = true
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro"
            )
            // Sign with debug key so downloaded GitHub Release APKs can be sideloaded immediately
            // on phones and Android TVs without manual re-signing.
            signingConfig = signingConfigs.getByName("debug")
        }
        debug {
            isDebuggable = true
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    packaging {
        jniLibs {
            useLegacyPackaging = true
        }
    }
}

dependencies {
    val media3Version = "1.5.0"
    implementation("androidx.media3:media3-exoplayer:$media3Version")
    implementation("androidx.media3:media3-exoplayer-hls:$media3Version")
    implementation("androidx.media3:media3-ui:$media3Version")
}
