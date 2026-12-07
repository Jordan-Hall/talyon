
# ONNX Runtime calls back into these classes from JNI (the offline voice).
-keep class ai.onnxruntime.** { *; }
# sherpa-onnx (offline listening) reads these config classes and calls these methods from JNI.
-keep class com.k2fsa.sherpa.onnx.** { *; }
# zstd-jni (delta updates) reads and writes these classes' fields from JNI.
-keep class com.github.luben.zstd.** { *; }
