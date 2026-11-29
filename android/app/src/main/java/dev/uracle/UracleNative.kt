package dev.uracle

/** Thin JNI wrapper over `liburacle_ffi.so`. */
class UracleNative private constructor() {

    fun interface ProgressListener {
        fun onProgress(downloaded: Long, total: Long, speedBps: Long, stage: Int)
    }

    companion object {
        init { System.loadLibrary("uracle_ffi") }

        /** Blocking. Call from Dispatchers.IO / background Thread, never UI. */
        @JvmStatic
        external fun download(
            url: String, dest: String, threads: Int, overwrite: Boolean,
            listener: ProgressListener
        ): String

        /** Returns JSON with a suggested filename + detected format. */
        @JvmStatic
        external fun inspect(url: String): String

        @JvmStatic
        external fun cancel()

        @JvmStatic
        external fun version(): String
    }
}
