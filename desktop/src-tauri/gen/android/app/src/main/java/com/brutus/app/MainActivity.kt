package com.brutus.app

import android.os.Bundle

class MainActivity : TauriActivity() {
  override fun onCreate(savedInstanceState: Bundle?) {
    // No enableEdgeToEdge(): the WebView must stay below the status bar and
    // above the navigation bar, otherwise the topbar/rail sit under the
    // system bars and become unusable on real phones.
    super.onCreate(savedInstanceState)
  }
}
