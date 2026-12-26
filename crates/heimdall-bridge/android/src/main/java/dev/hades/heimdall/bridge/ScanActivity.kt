package dev.hades.heimdall.bridge

import android.app.Activity
import android.content.Intent
import android.graphics.Color
import android.os.Bundle
import android.util.Log
import android.util.Size
import android.view.Gravity
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.widget.Button
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView
import androidx.appcompat.app.AppCompatActivity
import androidx.camera.core.CameraSelector
import androidx.camera.core.CameraState
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import androidx.camera.core.Preview
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.core.content.ContextCompat
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import com.google.zxing.BinaryBitmap
import com.google.zxing.DecodeHintType
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.ReaderException
import com.google.zxing.common.HybridBinarizer
import com.google.zxing.qrcode.QRCodeReader
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors

/**
 * Shows the camera until it reads a QR code. Needs the camera permission already
 * granted. Turning the phone recreates it, which also turns the image.
 */
class ScanActivity : AppCompatActivity() {
    companion object {
        const val TEXT = "text"
        const val RESULT_CAMERA_FAILED = Activity.RESULT_FIRST_USER

        /** The default, 640x480, is short for a dense code held at arm's length. */
        private val ANALYSIS_SIZE = Size(1280, 720)
    }

    private lateinit var preview: PreviewView
    private lateinit var analysis: ExecutorService

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        analysis = Executors.newSingleThreadExecutor()
        preview = PreviewView(this)
        setContentView(layout())

        val cameras = ProcessCameraProvider.getInstance(this)
        val open = Runnable {
            if (isDestroyed) return@Runnable
            try {
                show(cameras.get())
            } catch (e: Exception) {
                fail(e)
            }
        }
        cameras.addListener(open, ContextCompat.getMainExecutor(this))
    }

    override fun onDestroy() {
        super.onDestroy()
        analysis.shutdown()
    }

    private fun show(cameras: ProcessCameraProvider) {
        val image = Preview.Builder().build()
        image.setSurfaceProvider(preview.surfaceProvider)

        val size = ResolutionStrategy(
            ANALYSIS_SIZE,
            ResolutionStrategy.FALLBACK_RULE_CLOSEST_HIGHER_THEN_LOWER,
        )
        val reading = ImageAnalysis.Builder()
            .setResolutionSelector(ResolutionSelector.Builder().setResolutionStrategy(size).build())
            .build()
        reading.setAnalyzer(analysis) { frame ->
            val text = frame.use { read(it) }
            if (text != null) finishWith(text)
        }

        cameras.unbindAll()
        val camera =
            cameras.bindToLifecycle(this, CameraSelector.DEFAULT_BACK_CAMERA, image, reading)
        camera.cameraInfo.cameraState.observe(this) { state ->
            val error = state.error
            // The other errors go away by themselves, or CameraX tries again.
            if (error?.type == CameraState.ErrorType.CRITICAL) fail(error.cause)
        }
    }

    /** ZXing finds the code in any rotation, so the frame goes in as it came. */
    private fun read(frame: ImageProxy): String? {
        val brightness = frame.planes[0]
        val bytes = ByteArray(brightness.buffer.remaining())
        brightness.buffer.get(bytes)
        val source = PlanarYUVLuminanceSource(
            bytes,
            brightness.rowStride,
            frame.height,
            0,
            0,
            frame.width,
            frame.height,
            false,
        )
        val image = BinaryBitmap(HybridBinarizer(source))
        return try {
            QRCodeReader().decode(image, mapOf(DecodeHintType.TRY_HARDER to true)).text
        } catch (_: ReaderException) {
            null
        } catch (e: RuntimeException) {
            // A malformed code must not close the app.
            Log.w(LOG_TAG, "ZXing failed on a frame", e)
            null
        }
    }

    private fun finishWith(text: String) = runOnUiThread {
        setResult(Activity.RESULT_OK, Intent().putExtra(TEXT, text))
        finish()
    }

    private fun fail(cause: Throwable?) {
        Log.e(LOG_TAG, "The camera did not open", cause)
        setResult(RESULT_CAMERA_FAILED)
        finish()
    }

    private fun layout(): FrameLayout {
        val gap = (16 * resources.displayMetrics.density).toInt()
        val hint = TextView(this)
        hint.text = "Aponte para o código no outro celular"
        hint.textSize = 18f
        hint.gravity = Gravity.CENTER
        hint.setTextColor(Color.WHITE)

        val cancel = Button(this)
        cancel.text = "Cancelar"
        cancel.isAllCaps = false
        cancel.setOnClickListener { finish() }

        val panel = LinearLayout(this)
        panel.orientation = LinearLayout.VERTICAL
        panel.gravity = Gravity.CENTER_HORIZONTAL
        // Dark enough for white text over any image.
        panel.setBackgroundColor(Color.argb(200, 0, 0, 0))
        panel.addView(hint, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT))
        val below = LinearLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT)
        below.topMargin = gap
        panel.addView(cancel, below)
        ViewCompat.setOnApplyWindowInsetsListener(panel) { view, insets ->
            val bars = insets.getInsets(
                WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout(),
            )
            view.setPadding(gap + bars.left, gap, gap + bars.right, gap + bars.bottom)
            insets
        }

        val screen = FrameLayout(this)
        screen.setBackgroundColor(Color.BLACK)
        screen.addView(preview, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
        screen.addView(
            panel,
            FrameLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT, Gravity.BOTTOM),
        )
        return screen
    }
}
