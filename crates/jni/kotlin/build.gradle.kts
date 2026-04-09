plugins {
    kotlin("jvm") version "1.9.25"
    `maven-publish`
}

group = "dev.filescope"
version = "0.1.0"

repositories {
    mavenCentral()
}

dependencies {
    implementation("org.junit.platform:junit-platform-launcher:1.10.2")
    compileOnly("org.junit.jupiter:junit-jupiter-api:5.10.2")
}

kotlin {
    jvmToolchain(17)
}

publishing {
    publications {
        create<MavenPublication>("maven") {
            artifactId = "filescope-junit"
            from(components["java"])
        }
    }
}
