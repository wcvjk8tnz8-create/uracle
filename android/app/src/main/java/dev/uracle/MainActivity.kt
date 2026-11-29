package dev.uracle

import android.app.Activity
import android.app.AlertDialog
import android.content.Intent
import android.graphics.Color
import android.media.MediaScannerConnection
import android.os.Bundle
import android.os.Environment
import android.text.InputType
import android.view.Gravity
import android.view.ViewGroup
import android.widget.AdapterView
import android.widget.ArrayAdapter
import android.widget.Button
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.ListView
import android.widget.ProgressBar
import android.widget.TextView
import org.json.JSONObject
import java.io.File

class MainActivity : Activity() {

    private lateinit var linkInput: EditText
    private lateinit var nameInput: EditText
    private lateinit var threadsInput: EditText
    private lateinit var progress: ProgressBar
    private lateinit var status: TextView
    private lateinit var startButton: Button
    private lateinit var listView: ListView
    private val items = mutableListOf<File>()
    private var busy = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val pad = (16 * resources.displayMetrics.density).toInt()

        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(pad, pad, pad, pad)
        }

        root.addView(TextView(this).apply {
            text = "Uracle"
            textSize = 26f
            gravity = Gravity.CENTER
        })
        root.addView(TextView(this).apply {
            text = "Rust 引擎 · 並行分段 · 自動識別封裝格式"
            textSize = 12f
            gravity = Gravity.CENTER
            setTextColor(Color.GRAY)
            setPadding(0, 4, 0, pad)
        })

        linkInput = edit("https://example.com/video.mp4", InputType.TYPE_TEXT_VARIATION_URI)
        root.addView(sectionLabel("連結"))
        root.addView(linkInput)

        nameInput = edit("video.mp4", InputType.TYPE_CLASS_TEXT)
        root.addView(sectionLabel("檔名（可修改）"))
        root.addView(nameInput)

        threadsInput = edit("12", InputType.TYPE_CLASS_NUMBER).also {
            it.setText("12")
        }
        root.addView(sectionLabel("並行連線數 1–32"))
        root.addView(threadsInput)

        val probeButton = Button(this).apply { text = "識別連結" }
        root.addView(probeButton)

        progress = ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal).apply {
            max = 100
        }
        root.addView(progress)

        status = TextView(this).apply {
            text = "Ready · ${UracleNative.version()}"
            textSize = 12f
            setPadding(0, 6, 0, 6)
        }
        root.addView(status)

        val row = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        startButton = Button(this).apply { text = "開始下載" }
        val cancelButton = Button(this).apply { text = "取消" }
        row.addView(startButton, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        row.addView(cancelButton, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        root.addView(row)

        root.addView(sectionLabel("檔案庫（點擊播放 · 長按刪除）"))
        listView = ListView(this)
        root.addView(listView, LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f
        ))

        setContentView(root)

        probeButton.setOnClickListener { probe() }
        linkInput.setOnFocusChangeListener { _, hasFocus ->
            if (!hasFocus && linkInput.text.isNotBlank()) probe()
        }
        startButton.setOnClickListener { startDownload() }
        cancelButton.setOnClickListener { UracleNative.cancel() }
        listView.onItemClickListener = AdapterView.OnItemClickListener { _, _, pos, _ ->
            open(items[pos])
        }
        listView.onItemLongClickListener = AdapterView.OnItemLongClickListener { _, _, pos, _ ->
            confirmDelete(items[pos]); true
        }

        refreshFiles()
    }

    private fun sectionLabel(s: String) = TextView(this).apply {
        text = s
        textSize = 12f
        setTextColor(Color.GRAY)
        setPadding(0, 10, 0, 2)
    }

    private fun edit(hint: String, type: Int) = EditText(this).apply {
        this.hint = hint
        isSingleLine = true
        inputType = type
    }

    private fun probe() {
        val url = linkInput.text.toString().trim()
        if (url.isEmpty()) return
        Thread {
            val raw = try { UracleNative.inspect(url) } catch (t: Throwable) { "{\"ok\":false}" }
            runOnUiThread {
                val j = try { JSONObject(raw) } catch (_: Exception) { JSONObject() }
                if (j.optBoolean("ok")) {
                    nameInput.setText(j.optString("suggested_name", "video.mp4"))
                    status.text = if (j.optBoolean("hls"))
                        "HLS 串流 · 將自動合併分片（fMP4→MP4 / TS→MPEG-TS）"
                    else "識別為 ${j.optString("format", "MP4")} · 檔名可修改"
                } else {
                    status.text = "無法識別，仍可手動填寫檔名"
                }
            }
        }.start()
    }

    private fun startDownload() {
        if (busy) return
        val url = linkInput.text.toString().trim()
        if (url.isEmpty()) { status.text = "請輸入網址"; return }
        val name = nameInput.text.toString().trim().ifEmpty { "video.mp4" }
        val threads = threadsInput.text.toString().toIntOrNull()?.coerceIn(1, 32) ?: 12

        val dir = getExternalFilesDir(Environment.DIRECTORY_MOVIES) ?: filesDir
        dir.mkdirs()
        val dest = File(dir, name).absolutePath

        busy = true
        startButton.isEnabled = false
        progress.progress = 0
        status.text = "準備中…"

        Thread {
            val listener = UracleNative.ProgressListener { d, total, speed, stage ->
                runOnUiThread {
                    progress.isIndeterminate = total == 0L
                    if (total > 0) progress.progress = ((d * 100 / total).toInt()).coerceAtMost(100)
                    status.text = "${stageName(stage)} · ${human(d)} · ${human(speed)}/s"
                }
            }
            val raw = try {
                UracleNative.download(url, dest, threads, true, listener)
            } catch (t: Throwable) {
                JSONObject().put("ok", false)
                    .put("error", t.message ?: t.javaClass.simpleName).toString()
            }
            runOnUiThread {
                busy = false
                startButton.isEnabled = true
                val j = try { JSONObject(raw) } catch (_: Exception) { JSONObject() }
                if (j.optBoolean("ok")) {
                    val saved = File(j.optString("path", dest))
                    progress.isIndeterminate = false
                    progress.progress = 100
                    status.text = "已儲存：${saved.name}  [${j.optString("format", "MP4")}]"
                    MediaScannerConnection.scanFile(
                        this, arrayOf(saved.absolutePath),
                        arrayOf(j.optString("mime", "video/mp4")), null
                    )
                    refreshFiles()
                } else {
                    status.text = "失敗：${j.optString("error")}"
                }
            }
        }.start()
    }

    private fun open(file: File) {
        startActivity(Intent(this, PlayerActivity::class.java).putExtra(PlayerActivity.EXTRA_PATH, file.absolutePath))
    }

    private fun confirmDelete(file: File) {
        AlertDialog.Builder(this)
            .setTitle("刪除檔案？")
            .setMessage(file.name)
            .setPositiveButton("刪除") { _, _ -> file.delete(); refreshFiles() }
            .setNegativeButton("取消", null)
            .show()
    }

    private fun refreshFiles() {
        val dir = getExternalFilesDir(Environment.DIRECTORY_MOVIES) ?: filesDir
        items.clear()
        dir.listFiles()?.filter { it.isFile && !it.name.startsWith(".") }
            ?.sortedByDescending { it.lastModified() }?.let { items.addAll(it) }
        val labels = items.map { "${it.name}  ·  ${formatOf(it)}  ·  ${human(it.length())}" }
        listView.adapter = ArrayAdapter(this, android.R.layout.simple_list_item_1, labels)
        if (items.isEmpty()) status.text = "尚無檔案 · 下載後點擊即可播放"
    }

    private fun formatOf(f: File) = when (f.extension.lowercase()) {
        "mp4" -> "MP4"; "mov" -> "MOV"; "m4v" -> "M4V"
        "ts" -> "MPEG-TS"; "webm" -> "WebM"; "mkv" -> "MKV"
        "mp3" -> "MP3"; "m4a" -> "M4A"
        else -> f.extension.uppercase().ifEmpty { "Unknown" }
    }

    private fun stageName(stage: Int) = when (stage) {
        0 -> "探測"; 1 -> "下載中"; 2 -> "合併中"; else -> "完成"
    }

    private fun human(n: Long): String {
        val mb = n / 1_048_576.0
        return if (mb >= 1) String.format("%.2f MB", mb) else String.format("%.0f KB", n / 1024.0)
    }
}
