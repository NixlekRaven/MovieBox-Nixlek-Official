plugins { id("com.android.library") }
android {
    namespace = "com.nixlek.moviebox.core"
    compileSdk {
        version = release(37) { minorApiLevel = 1 }
    }
    defaultConfig { minSdk = 26 }
}
