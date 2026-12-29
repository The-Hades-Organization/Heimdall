package app.tauri.annotation

// Stand-ins for the annotations of Tauri, from 1.x, that `BridgePlugin` still has.

annotation class TauriPlugin(val permissions: Array<Permission> = [])

annotation class Permission(val strings: Array<String> = [], val alias: String = "")

@Retention(AnnotationRetention.RUNTIME)
annotation class Command

@Retention(AnnotationRetention.RUNTIME)
annotation class PermissionCallback

@Retention(AnnotationRetention.RUNTIME)
annotation class ActivityCallback
