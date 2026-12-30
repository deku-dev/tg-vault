package dev.deku.tgvault

import android.os.Bundle
import android.util.Log
import androidx.activity.enableEdgeToEdge
import java.io.File

class MainActivity : TauriActivity() {
  override fun onCreate(savedInstanceState: Bundle?) {
    val prevHandler = Thread.getDefaultUncaughtExceptionHandler()
    Thread.setDefaultUncaughtExceptionHandler { thread, throwable ->
      try {
        Log.e("TgVaultCrash", "Uncaught exception on ${thread.name}", throwable)
        File(cacheDir, "last_crash.txt").writeText(Log.getStackTraceString(throwable))
      } catch (_: Throwable) {}
      prevHandler?.uncaughtException(thread, throwable)
    }

    try {
      enableEdgeToEdge()
    } catch (e: Throwable) {
      Log.w("TgVault", "enableEdgeToEdge skipped: ${e.message}")
    }
    super.onCreate(savedInstanceState)
  }
}
