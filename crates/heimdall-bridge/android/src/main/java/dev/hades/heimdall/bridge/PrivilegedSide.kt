package dev.hades.heimdall.bridge

import android.content.Context
import android.util.Log
import java.io.File

/** What the app prepares for the program that ADB runs with the shell uid. */
internal object PrivilegedSide {
    private const val PROGRAM = "libheimdall_privileged.so"

    private const val NO_STORAGE =
        "O armazenamento do celular não está disponível. Reinicie o celular e tente de novo."
    private const val NOT_MAIN_USER =
        "O Heimdall só guarda e copia saves no usuário principal do celular. " +
            "Abra o Heimdall nele e tente de novo."
    private const val NO_PROGRAM =
        "A instalação do Heimdall está incompleta. Instale o app de novo e repita."

    /** Android only extracts it because the build asks for the legacy packaging. */
    fun program(context: Context): String {
        requireMainUser(context)
        val program = File(context.applicationInfo.nativeLibraryDir, PROGRAM)
        if (!program.canExecute()) {
            Log.e(LOG_TAG, "Missing or not executable: $program")
            throw ReadableFailure(NO_PROGRAM)
        }
        return program.path
    }

    /** Folders where parcels wait, shared with the program. */
    fun createBoxes(context: Context) {
        val folder = requireMainUser(context)
        for (name in listOf("outbox", "inbox", "ahead")) {
            val box = File(folder, name)
            // The program has another uid and none of this app's groups. Only the
            // two get this far: Android closes the parent folder to other apps.
            val open = (box.isDirectory || box.mkdir()) &&
                box.setReadable(true, false) &&
                box.setWritable(true, false) &&
                box.setExecutable(true, false)
            if (!open) {
                Log.e(LOG_TAG, "Could not prepare $box")
                throw ReadableFailure(NO_STORAGE)
            }
        }
    }

    /**
     * The program always uses the folders of the main user, so any other is
     * refused. Returns the folder of the app, which only the app can create.
     */
    private fun requireMainUser(context: Context): File {
        val folder = context.getExternalFilesDir(null) ?: throw ReadableFailure(NO_STORAGE)
        if (folder.path != "/storage/emulated/0/Android/data/${context.packageName}/files") {
            Log.e(LOG_TAG, "Unexpected app folder: $folder")
            throw ReadableFailure(NOT_MAIN_USER)
        }
        return folder
    }
}
