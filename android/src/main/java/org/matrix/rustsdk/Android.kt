package org.matrix.rustsdk

import android.content.Context

// The Matrix SDK exports this exact JNI name; its AAR doesn't provide the JVM declaration.
internal object Android {
    init { System.loadLibrary("matrix_sdk_ffi") }

    @JvmStatic external fun init(context: Context)
}
