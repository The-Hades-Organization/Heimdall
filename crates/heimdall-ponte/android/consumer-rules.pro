# Nomes procurados pelo Rust via JNI.
-keep class dev.hades.heimdall.ponte.Nucleo { *; }
-keep interface dev.hades.heimdall.ponte.Progresso { *; }
-keep class dev.hades.heimdall.ponte.NucleoPrivilegiado { *; }

# Criada por nome pelo Shizuku, em outro processo.
-keep class dev.hades.heimdall.ponte.ServicoPrivilegiado { public <init>(...); }
