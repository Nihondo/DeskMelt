plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
}

android {
    namespace = "com.dmng.deskmelt.android"
    compileSdk = 37

    defaultConfig {
        applicationId = "com.dmng.deskmelt.android"
        // Android 13: the Retroid Pocket 4 Pro, the first test device (docs/plan/android-client-plan.md §5).
        minSdk = 33
        targetSdk = 36
        versionCode = 2
        versionName = "0.9.0"
        ndk {
            abiFilters += listOf("arm64-v8a")
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro",
            )
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    buildFeatures {
        compose = true
    }

    sourceSets {
        // `scripts/build-android.sh` writes the UniFFI Kotlin bindings and the native library here (git-ignored).
        getByName("main") {
            kotlin.directories.add("src/main/generated")
            jniLibs.directories.add("src/main/jniLibs")
        }
    }
}

dependencies {
    val composeBom = platform("androidx.compose:compose-bom:2026.09.00")
    implementation(composeBom)
    implementation("androidx.activity:activity-compose:1.13.0")
    implementation("androidx.compose.material3:material3")
    // The icons of the iPad look (menu, keyboard, refresh, lock…); the BOM sets the version.
    implementation("androidx.compose.material:material-icons-extended")
    implementation("androidx.compose.ui:ui")
    implementation("androidx.core:core-ktx:1.19.1")
    // QR scanning (A-36): CameraX for the picture and ML Kit's bundled model (no Google Play services needed) for the code.
    implementation("androidx.camera:camera-camera2:1.4.2")
    implementation("androidx.camera:camera-lifecycle:1.4.2")
    implementation("androidx.camera:camera-view:1.4.2")
    implementation("com.google.mlkit:barcode-scanning:17.3.0")
    // UniFFI's Kotlin bindings call the native library through JNA.
    implementation("net.java.dev.jna:jna:5.19.1@aar")
    testImplementation("junit:junit:4.13.2")
}
