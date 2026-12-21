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
    }
}

rootProject.name = "wwmtf-android"

include(":app")

// HyperChad's Android Views toolkit ships in the same git checkout as the
// `hyperchad_renderer_android` crate this app links, so Cargo.lock pins the
// Kotlin and the Rust halves to one commit. Ask Cargo where that checkout is.
val metadata = providers.exec {
    workingDir = settingsDir
    commandLine("cargo", "metadata", "--format-version", "1", "--locked")
}.standardOutput.asText.get()
@Suppress("UNCHECKED_CAST")
val packages = (JsonSlurper().parseText(metadata) as Map<String, Any>)["packages"] as List<Map<String, Any>>
val androidHost = packages.first { it["name"] == "hyperchad_renderer_android" }
// `-Phyperchad.toolkit=<dir>` uses a local toolkit instead, while developing it.
val toolkit = providers.gradleProperty("hyperchad.toolkit").orNull?.let(::file)
    ?: file(androidHost["manifest_path"] as String).parentFile.resolve("toolkit/views")
include(":views")
project(":views").projectDir = toolkit
