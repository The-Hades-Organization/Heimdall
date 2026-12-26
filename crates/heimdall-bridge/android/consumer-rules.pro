# Name looked up by Rust through JNI.
-keep class dev.hades.heimdall.bridge.PrivilegedCore { *; }

# Created by name by Shizuku, in another process.
-keep class dev.hades.heimdall.bridge.PrivilegedService { public <init>(...); }
