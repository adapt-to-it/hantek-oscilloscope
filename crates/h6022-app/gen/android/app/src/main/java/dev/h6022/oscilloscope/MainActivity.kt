package dev.h6022.oscilloscope

import android.graphics.Color
import android.os.Bundle
import android.view.View
import androidx.activity.SystemBarStyle
import androidx.activity.enableEdgeToEdge
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat

class MainActivity : TauriActivity() {
  override fun onCreate(savedInstanceState: Bundle?) {
    // L'interfaccia è sempre scura: icone chiare sulle barre di sistema, anche col tema chiaro di Android.
    enableEdgeToEdge(
      statusBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
      navigationBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
    )
    super.onCreate(savedInstanceState)
    // La WebView non riceve in modo affidabile la barra di navigazione in env(safe-area-inset-*): i margini
    // delle barre di sistema e del notch li applica qui la vista che la contiene, e gli inset vengono consumati
    // perché la pagina non li sommi una seconda volta.
    val content = findViewById<View>(android.R.id.content)
    content.setBackgroundColor(Color.rgb(0x0d, 0x10, 0x13))
    ViewCompat.setOnApplyWindowInsetsListener(content) { view, insets ->
      val bars = insets.getInsets(WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout())
      view.setPadding(bars.left, bars.top, bars.right, bars.bottom)
      WindowInsetsCompat.CONSUMED
    }
  }
}
