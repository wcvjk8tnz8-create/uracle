package dev.uracle

/**
 * Thin JNI wrapper over `liburacle_ffi.so`.
 *
 * The Rust side owns the download engine; this class only marshals the
 * progress callback (which arrives on Rust worker threads) onto the caller.
 */
class UracleNative private constructor() {

    fun interface ProgressListener {
        fun onProgress(downloaded: Long, total: Long, speedBps: Long, stage: Int)
    }

    companion object {
        init {
            System.loadLibrary("uracle_ffi")
        }

        /** Blocking. Call from Dispatchers.IO / a background Thread, never the UI thread. */
        @JvmStatic
        external fun download(
            url: String,
            dest: String,
            threads: Int,
            overwrite: Boolean,
            listener: ProgressListener
        ): String

        @JvmStatic
        external fun cancel()

        @JvmStatic
        external fun version(): String
    }
}
