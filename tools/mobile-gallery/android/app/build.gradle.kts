import groovy.json.JsonSlurper
import java.util.Properties

plugins {
    id("com.android.application")
}

// The Cargo workspace this project packages, and the package in it to build.
val workspace = rootDir.resolve("../../..")
val rustPackage = "cpui-mobile-gallery"
val abis = providers.gradleProperty("cpui.abis").get().split(',').map(String::trim)
val minimumSdk = 26

// Find the Java sources shipped by CPUI and whichever optional crates the app uses.
val cpuiJava = providers.exec {
    workingDir = workspace
    commandLine("cargo", "metadata", "--format-version", "1")
}.standardOutput.asText.get().let { metadata ->
    @Suppress("UNCHECKED_CAST")
    val packages = (JsonSlurper().parseText(metadata) as Map<String, Any>)["packages"]
        as List<Map<String, Any>>
    val bridges = setOf("cpui", "cpui-notify", "cpui-documents")
    packages.filter { it["name"] in bridges }
        .map { File(it["manifest_path"] as String).resolveSibling("android/java") }
}

val rustLibraries = layout.buildDirectory.dir("rust").get().asFile

// Release signing reads `keystore.properties` beside this project when it exists:
// storeFile, storePassword, keyAlias and keyPassword. Never commit that file.
val keystore = rootDir.resolve("keystore.properties").takeIf(File::exists)?.let { file ->
    Properties().apply { file.inputStream().use { load(it) } }
}

android {
    namespace = "dev.cpui.gallery"
    compileSdk = 36
    ndkVersion = "28.2.13676358"

    defaultConfig {
        applicationId = "dev.cpui.gallery"
        minSdk = minimumSdk
        targetSdk = 36
        versionCode = 1
        versionName = "0.1.0"
        ndk {
            abiFilters += abis
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_11
        targetCompatibility = JavaVersion.VERSION_11
    }

    sourceSets {
        getByName("main") {
            java.directories.addAll(cpuiJava.map { it.path })
            jniLibs.directories.add(rustLibraries.path)
        }
    }

    signingConfigs {
        keystore?.let { properties ->
            create("release") {
                storeFile = rootDir.resolve(properties.getProperty("storeFile"))
                storePassword = properties.getProperty("storePassword")
                keyAlias = properties.getProperty("keyAlias")
                keyPassword = properties.getProperty("keyPassword")
            }
        }
    }

    buildTypes {
        release {
            // JNI looks up the activity and the optional integration classes by name.
            isMinifyEnabled = false
            signingConfig = signingConfigs.findByName("release")
        }
    }
}

// Builds the Rust library for each ABI with cargo-ndk, which points Cargo at the NDK's linker,
// into the directory the packaging reads native libraries from.
val cargoBuild = tasks.register<Exec>("cargoBuild") {
    workingDir = workspace
    environment("ANDROID_NDK_HOME", androidComponents.sdkComponents.ndkDirectory.get().asFile.path)
    commandLine(
        listOf("cargo", "ndk") +
            abis.flatMap { listOf("--target", it) } +
            listOf("--platform", minimumSdk.toString(), "--output-dir", rustLibraries.path) +
            listOf("build", "--release", "--package", rustPackage),
    )
    // Cargo decides what is out of date.
    outputs.upToDateWhen { false }
}

tasks.named("preBuild") {
    dependsOn(cargoBuild)
}
