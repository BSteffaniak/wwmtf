package com.wwmtf.android

import android.app.Activity
import android.content.Intent
import android.os.Bundle
import com.hyperchad.android.HyperChadView

/** Shows the wwmtf server's pages with HyperChad's Android Views toolkit. */
class MainActivity : Activity() {
    private lateinit var view: HyperChadView

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        System.loadLibrary("wwmtf_mobile")
        view = HyperChadView(this)
        view.onTitle = { title = it ?: "Words with More Than Friends" }
        setContentView(view)
        view.start()
        // Back goes back a page; on the first page it leaves the app.
        view.handleBack(this)
        open(intent)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        open(intent)
    }

    /**
     * Goes to the page a `wwmtf://` link names: the browser hands a Google
     * sign-in started here back as `wwmtf://auth/google/callback?…`, and the
     * app finishes it with the sign-in cookie only it holds.
     */
    private fun open(intent: Intent?) {
        val link = intent?.data ?: return
        if (link.scheme != "wwmtf" || link.host != "auth") return
        val path = "/auth" + (link.encodedPath ?: "")
        view.open(link.encodedQuery?.let { "$path?$it" } ?: path)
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
