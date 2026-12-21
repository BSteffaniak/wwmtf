package com.wwmtf.android

import android.app.Activity
import android.os.Bundle
import com.hyperchad.android.HyperChadView

/** Shows the wwmtf server's pages with HyperChad's Android Views toolkit. */
class MainActivity : Activity() {
    private lateinit var view: HyperChadView

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        System.loadLibrary("wwmtf_android")
        view = HyperChadView(this)
        view.onTitle = { title = it ?: "Words with More Than Friends" }
        setContentView(view)
        view.start()
        // Back goes back a page; on the first page it leaves the app.
        view.handleBack(this)
    }

    @Deprecated("Superseded by the back invoked callback on Android 13+")
    override fun onBackPressed() {
        if (!view.back()) super.onBackPressed()
    }

    override fun onDestroy() {
        view.stop()
        super.onDestroy()
    }
}
