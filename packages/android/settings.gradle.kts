import groovy.json.JsonSlurper

pluginManagement {
    repositories {
        google()
        mavenCentral()
        gradlePluginPortal()
    }
}

dependencyResolutionManagement {
    repositories {
        google()
        mavenCentral()
        // The Kotlin half of rustls-platform-verifier, which checks HTTPS
        // certificates against Android's trust store.
        maven {
            url = uri("https://github.com/rustls/rustls-platform-verifier/raw/maven-archive/android-release-support/maven/")
            content { includeGroup("org.rustls") }
        }
    }
}

rootProject.name = "wwmtf-android"

include(":app")

// HyperChad's Android Views toolkit ships in the same git checkout as the
// `hyperchad_renderer_android` crate this app links, so Cargo.lock pins the
// Kotlin and the Rust halves to one commit. Ask Cargo where that checkout is.
// `-Phyperchad.cargoConfig=<file>` passes the same extra Cargo configuration the
// app's Rust build gets (see app/build.gradle.kts).
val cargoConfig = providers.gradleProperty("hyperchad.cargoConfig").orNull
val metadata = providers.exec {
    workingDir = settingsDir
    commandLine(
        listOf("cargo", "metadata", "--format-version", "1") +
            (cargoConfig?.let { listOf("--config", it) } ?: listOf("--locked")),
    )
}.standardOutput.asText.get()
@Suppress("UNCHECKED_CAST")
val packages = (JsonSlurper().parseText(metadata) as Map<String, Any>)["packages"] as List<Map<String, Any>>
val androidHost = packages.first { it["name"] == "hyperchad_renderer_android" }
// The verifier's Kotlin half must match the crate Cargo resolved.
val rustlsVerifier = packages.first { it["name"] == "rustls-platform-verifier-android" }["version"] as String
gradle.beforeProject { extensions.extraProperties["hyperchad.rustlsPlatformVerifier"] = rustlsVerifier }
// `-Phyperchad.toolkit=<dir>` uses a local toolkit instead, while developing it.
val toolkit = providers.gradleProperty("hyperchad.toolkit").orNull?.let(::file)
    ?: file(androidHost["manifest_path"] as String).parentFile.resolve("toolkit/views")
include(":views")
project(":views").projectDir = toolkit
