package dev.uracle

import android.app.Activity
import android.os.Bundle
import android.os.Environment
import android.view.Gravity
import android.widget.Button
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.ProgressBar
import android.widget.TextView
import org.json.JSONObject
import java.io.File
import java.net.URL

class MainActivity : Activity() {

    private lateinit var urlInput: EditText
    private lateinit var progress: ProgressBar
    private lateinit var status: TextView
    private lateinit var startButton: Button
    private var busy = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        val pad = (16 * resources.displayMetrics.density).toInt()
        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(pad, pad * 2, pad, pad)
        }

        root.addView(TextView(this).apply {
            text = "Uracle"
            textSize = 28f
            gravity = Gravity.CENTER
        })
        root.addView(TextView(this).apply {
            text = "貼上你有權儲存的直鏈 MP4 / VOD m3u8"
            textSize = 13f
            setPadding(0, pad, 0, pad)
        })

        urlInput = EditText(this).apply {
            hint = "https://example.com/video.mp4"
            isSingleLine = true
        }
        root.addView(urlInput)

        progress = ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal).apply {
            max = 100
            isIndeterminate = false
        }
        root.addView(progress)

        status = TextView(this).apply {
            text = "Ready · ${UracleNative.version()}"
            textSize = 13f
            setPadding(0, pad / 2, 0, pad / 2)
        }
        root.addView(status)

        startButton = Button(this).apply { text = "下載" }
        root.addView(startButton)
        val cancelButton = Button(this).apply { text = "取消" }
        root.addView(cancelButton)

        startButton.setOnClickListener { startDownload() }
        cancelButton.setOnClickListener { UracleNative.cancel() }

        setContentView(root)
    }

    private fun startDownload() {
        if (busy) return
        val url = urlInput.text.toString().trim()
        if (url.isEmpty()) {
            status.text = "請輸入網址"
            return
        }

        val dir = getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS) ?: filesDir
        dir.mkdirs()

        var name = try {
            URL(url).path.substringAfterLast('/')
        } catch (_: Exception) {
            ""
        }
        if (name.isEmpty()) name = "uracle-${System.currentTimeMillis()}.ts"
        if (name.endsWith(".m3u8", ignoreCase = true)) {
            name = name.dropLast(5) + ".ts"
        }
        val dest = File(dir, name).absolutePath

        busy = true
        startButton.isEnabled = false
        progress.progress = 0
        status.text = "準備中…"

        Thread {
            val listener = UracleNative.ProgressListener { d, total, speed, stage ->
                runOnUiThread {
                    progress.isIndeterminate = total == 0L
                    if (total > 0) {
                        progress.progress = ((d * 100 / total).toInt()).coerceAtMost(100)
                    }
                    status.text = "${stageName(stage)} · ${human(d)} · ${human(speed)}/s"
                }
            }

            val raw = try {
                UracleNative.download(url, dest, 12, true, listener)
            } catch (t: Throwable) {
                JSONObject()
                    .put("ok", false)
                    .put("error", t.message ?: t.javaClass.simpleName)
                    .toString()
            }

            runOnUiThread {
                busy = false
                startButton.isEnabled = true
                val j = try { JSONObject(raw) } catch (_: Exception) { JSONObject() }
                if (j.optBoolean("ok")) {
                    progress.isIndeterminate = false
                    progress.progress = 100
                    status.text = "已儲存：${j.optString("path")}\n大小 ${human(File(dest).length())}"
                } else {
                    status.text = "失敗：${j.optString("error")}"
                }
            }
        }.start()
    }

    private fun stageName(stage: Int) = when (stage) {
        0 -> "探測"
        1 -> "下載中"
        2 -> "合併中"
        else -> "完成"
    }

    private fun human(n: Long): String {
        val mb = n / 1_048_576.0
        return if (mb >= 1) String.format("%.2f MB", mb) else String.format("%.0f KB", n / 1024.0)
    }
}
