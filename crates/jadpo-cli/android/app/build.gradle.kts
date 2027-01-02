import java.util.Properties

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
}

// What is this app's own, which `jadpo pages android` wrote.
val own = Properties().apply {
    rootProject.file("jadpo.properties").reader(Charsets.UTF_8).use { load(it) }
}

fun own(name: String): String =
    own.getProperty(name) ?: error("jadpo.properties has no `$name`: run `jadpo pages android` again")

fun quoted(text: String): String =
    "\"" + text.replace("\\", "\\\\").replace("\"", "\\\"").replace("$", "\\u0024") + "\""

android {
    namespace = "dev.jadpo.app"
    compileSdk = 37

    defaultConfig {
        applicationId = own("application_id")
        minSdk = 26
        targetSdk = 37
        versionCode = own("version_code").toInt()
        versionName = own("version_name")
        buildConfigField("String", "SITE", quoted(own("site")))
        buildConfigField("String", "START", quoted(own("start")))
        buildConfigField("String", "LINKS", quoted(own("links")))
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"))
        }
    }
    // Someone can read a page in a language their phone isn't set to, so every
    // phone has them all.
    bundle {
        language {
            enableSplit = false
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    buildFeatures {
        compose = true
        buildConfig = true
    }
}

dependencies {
    implementation(platform("androidx.compose:compose-bom:2026.09.00"))
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.foundation:foundation")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.activity:activity-compose:1.13.1")
    implementation("androidx.credentials:credentials:1.6.0")

    testImplementation("junit:junit:4.13.2")
    testImplementation("org.json:json:20250517")
}
