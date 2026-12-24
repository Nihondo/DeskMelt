plugins {
    id("com.android.application") version "9.5.1" apply false
    id("org.jetbrains.kotlin.plugin.compose") version "2.4.21" apply false
}

// The repository lives in Dropbox: keep Gradle's build output outside it (CLAUDE.md, Constraints).
// `scripts/build-android.sh` also moves the project cache (`--project-cache-dir`).
val buildRoot = file("${System.getProperty("user.home")}/Library/Caches/DeskMelt/android/gradle-build")
subprojects {
    layout.buildDirectory.set(buildRoot.resolve(name))
}
