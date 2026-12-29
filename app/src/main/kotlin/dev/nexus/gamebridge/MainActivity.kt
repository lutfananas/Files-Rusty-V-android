package dev.nexus.gamebridge

import android.app.Activity
import android.content.ContentValues
import android.content.Intent
import android.content.pm.ApplicationInfo
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.provider.MediaStore
import android.view.View
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.view.WindowInsets
import android.widget.ArrayAdapter
import android.widget.Button
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.Spinner
import android.widget.TextView
import android.widget.Toast
import java.time.LocalDateTime
import java.time.format.DateTimeFormatter
import java.util.concurrent.Executors

class MainActivity : Activity() {
    private class Game(val label: String, val id: String) { override fun toString() = label }

    private val root by lazy { Root(applicationContext) }
    private val worker = Executors.newSingleThreadExecutor()
    private val main = Handler(Looper.getMainLooper())

    private lateinit var status: TextView
    private lateinit var read: Button
    private lateinit var games: Spinner
    private lateinit var minutes: Spinner
    private lateinit var record: Button
    private lateinit var result: TextView
    private lateinit var share: Button

    private val refresh = object : Runnable {
        override fun run() {
            showRecording()
            if (root.isRecording) main.postDelayed(this, 3_000)
        }
    }

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        setContentView(build())
    }

    override fun onResume() {
        super.onResume()
        refresh.run()
    }

    override fun onPause() {
        main.removeCallbacks(refresh)
        super.onPause()
    }

    override fun onDestroy() {
        worker.shutdown()
        super.onDestroy()
    }

    // Actions

    private fun readPhone() {
        read.isEnabled = false
        status.text = "Meminta akses root…"
        background({ root.probe { section -> main.post { status.text = "Membaca: $section…" } } }) { report ->
            read.isEnabled = true
            if (report == null) {
                status.text = NO_ROOT
            } else {
                status.text = "Selesai. Laporannya disimpan di folder Download."
                send("hp", report)
            }
        }
    }

    private fun toggleRecording() {
        if (root.isRecording) {
            root.stopRecording()
            record.isEnabled = false
            result.text = "Menghentikan…"
            // The recorder finishes the interval it is in, and then writes the end of the log.
            main.postDelayed({ record.isEnabled = true; showRecording() }, 3_000)
            return
        }
        val game = games.selectedItem as? Game ?: return
        val seconds = MINUTES[minutes.selectedItemPosition] * 60
        record.isEnabled = false
        result.text = "Meminta akses root…"
        background({ root.available() && root.startRecording(game.id, seconds) }) { started ->
            record.isEnabled = true
            showRecording()
            if (!started) {
                result.text = NO_ROOT
            } else {
                packageManager.getLaunchIntentForPackage(game.id)?.let(::startActivity)
            }
        }
    }

    private fun showRecording() {
        val recording = root.isRecording
        record.text = if (recording) "Hentikan rekaman" else "Rekam dan buka game"
        val data = root.log.takeIf { it.exists() && it.length() > 0 }?.let { parseRecording(it.readText()) }
        share.visibility = if (data != null && data.samples.isNotEmpty() && !recording) View.VISIBLE else View.GONE
        result.text = when {
            recording -> "Sedang merekam ${data?.game.orEmpty()} (${(data?.samples?.size ?: 0) * (data?.step ?: 5) / 60} menit). " +
                "Main seperti biasa, lalu kembali ke sini."
            data == null || data.samples.isEmpty() -> "Belum ada rekaman."
            else -> describe(data)
        }
    }

    private fun shareRecording() {
        val log = root.log.readText()
        send("game", "${describe(parseRecording(log))}\n\n## Data mentah\n${redact(log)}")
    }

    /** Saves to Download, which needs no permission, and offers the file to other apps. */
    private fun send(kind: String, text: String) {
        val name = "gamebridge-$kind-${LocalDateTime.now().format(DateTimeFormatter.ofPattern("yyyyMMdd-HHmmss"))}.txt"
        val head = "Game Bridge ${packageManager.getPackageInfo(packageName, 0).versionName}, ${Build.MODEL}, Android ${Build.VERSION.RELEASE}\n\n"
        background({ save(name, head + text) }) { uri ->
            if (uri == null) {
                Toast.makeText(this, "Laporan tidak bisa disimpan ke Download", Toast.LENGTH_LONG).show()
            } else {
                val intent = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_STREAM, uri)
                    .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                startActivity(Intent.createChooser(intent, name))
            }
        }
    }

    private fun save(name: String, text: String): Uri? {
        val values = ContentValues().apply {
            put(MediaStore.Downloads.DISPLAY_NAME, name)
            put(MediaStore.Downloads.MIME_TYPE, "text/plain")
        }
        val uri = contentResolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values) ?: return null
        contentResolver.openOutputStream(uri)?.use { it.write(text.toByteArray()) } ?: return null
        return uri
    }

    private fun <T> background(work: () -> T, done: (T) -> Unit) = worker.execute {
        val value = work()
        main.post { if (!isDestroyed) done(value) }
    }

    /** Apps that call themselves games come first; the others follow, because some games do not. */
    private fun installedGames(): List<Game> {
        val launchable = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER)
        return packageManager.queryIntentActivities(launchable, 0)
            .map { it.activityInfo.applicationInfo }
            .distinctBy { it.packageName }
            .filter { it.flags and ApplicationInfo.FLAG_SYSTEM == 0 && it.packageName != packageName }
            .map { (it.category == ApplicationInfo.CATEGORY_GAME) to Game(it.loadLabel(packageManager).toString(), it.packageName) }
            .sortedWith(compareBy({ !it.first }, { it.second.label.lowercase() }))
            .map { it.second }
    }

    // Views

    private fun build(): View {
        val page = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        page.addView(text("Game Bridge", 34f, Color.WHITE, bold = true))
        page.addView(text("Membaca kondisi sistem dan sesi game lewat root. Tidak ada pengaturan HP yang diubah.", 15f, MUTED))

        status = text("Memori, CPU, GPU, suhu, layar, dan layanan game. File, foto, pesan, dan akun tidak dibaca.", 15f, MUTED)
        read = button("Baca HP") { readPhone() }
        page.addView(card("1. Kondisi HP", status, read))

        val found = installedGames()
        games = Spinner(this).apply { adapter = choices(found); contentDescription = "Game" }
        minutes = Spinner(this).apply {
            adapter = choices(MINUTES.map { "Paling lama $it menit" })
            setSelection(1)
            contentDescription = "Lama rekaman"
        }
        record = button("Rekam dan buka game") { toggleRecording() }.apply { isEnabled = found.isNotEmpty() }
        page.addView(card("2. Rekam sesi game", games, minutes, record))

        result = text("", 15f, Color.WHITE).apply { setTextIsSelectable(true) }
        share = button("Bagikan rekaman") { shareRecording() }
        page.addView(card("3. Hasil", result, share))

        return ScrollView(this).apply {
            isFillViewport = true
            clipToPadding = false
            addView(page)
            setOnApplyWindowInsetsListener { v, insets ->
                val bars = insets.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout())
                v.setPadding(bars.left + dp(20), bars.top + dp(24), bars.right + dp(20), bars.bottom + dp(24))
                insets
            }
        }
    }

    private fun card(title: String, vararg content: View) = LinearLayout(this).apply {
        orientation = LinearLayout.VERTICAL
        background = GradientDrawable().apply { setColor(CARD); cornerRadius = dp(24).toFloat() }
        setPadding(dp(20), dp(18), dp(20), dp(18))
        layoutParams = LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT).apply { topMargin = dp(16) }
        addView(text(title, 20f, Color.WHITE, bold = true))
        content.forEach { addView(it, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT).apply { topMargin = dp(10) }) }
    }

    private fun text(value: String, size: Float, color: Int, bold: Boolean = false) = TextView(this).apply {
        text = value
        textSize = size
        setTextColor(color)
        setLineSpacing(0f, 1.15f)
        if (bold) typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
    }

    private fun button(label: String, action: () -> Unit) = Button(this, null, 0).apply {
        text = label
        textSize = 17f
        isAllCaps = false
        setTextColor(Color.WHITE)
        gravity = android.view.Gravity.CENTER
        minHeight = dp(52)
        isClickable = true
        isFocusable = true
        background = android.graphics.drawable.RippleDrawable(
            android.content.res.ColorStateList.valueOf(0x40FFFFFF),
            GradientDrawable().apply { setColor(BLUE); cornerRadius = dp(26).toFloat() }, null,
        )
        setOnClickListener { action() }
    }

    private fun <T> choices(items: List<T>) = ArrayAdapter(this, android.R.layout.simple_spinner_item, items)
        .apply { setDropDownViewResource(android.R.layout.simple_spinner_dropdown_item) }

    private fun dp(value: Int) = (value * resources.displayMetrics.density).toInt()

    private companion object {
        val MINUTES = listOf(5, 15, 30)
        const val BLUE = 0xFF0A6CE0.toInt()
        const val CARD = 0xFF1C1C1E.toInt()
        const val MUTED = 0xFFAEAEB2.toInt()
        const val NO_ROOT = "Akses root tidak didapat. Buka aplikasi root (Magisk, KernelSU, atau APatch), izinkan Game Bridge, lalu coba lagi."
    }
}
