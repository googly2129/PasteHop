package app.pastehop

import android.graphics.Canvas
import android.graphics.ColorFilter
import android.graphics.Paint
import android.graphics.Path
import android.graphics.PixelFormat
import android.graphics.RectF
import android.graphics.drawable.Drawable

/** The yellow slip with a folded corner. It always means "your text". */
class SlipDrawable(paper: Int, fold: Int, density: Float) : Drawable() {
    private val corner = 18 * density
    private val ear = 34 * density
    private val paperPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = paper }
    private val foldPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = fold }

    override fun draw(canvas: Canvas) {
        val b = RectF(bounds)
        val d = corner * 2
        canvas.drawPath(
            Path().apply {
                moveTo(b.left + corner, b.top)
                lineTo(b.right - ear, b.top)
                lineTo(b.right, b.top + ear)
                lineTo(b.right, b.bottom - corner)
                arcTo(b.right - d, b.bottom - d, b.right, b.bottom, 0f, 90f, false)
                lineTo(b.left + corner, b.bottom)
                arcTo(b.left, b.bottom - d, b.left + d, b.bottom, 90f, 90f, false)
                lineTo(b.left, b.top + corner)
                arcTo(b.left, b.top, b.left + d, b.top + d, 180f, 90f, false)
                close()
            },
            paperPaint,
        )
        val r = ear * 0.72f
        canvas.drawPath(
            Path().apply {
                moveTo(b.right - ear, b.top)
                lineTo(b.right, b.top + ear)
                lineTo(b.right - ear + r / 2, b.top + ear)
                arcTo(b.right - ear, b.top + ear - r, b.right - ear + r, b.top + ear, 90f, 90f, false)
                close()
            },
            foldPaint,
        )
    }

    override fun setAlpha(alpha: Int) = Unit

    override fun setColorFilter(filter: ColorFilter?) = Unit

    @Deprecated("Required by Drawable")
    override fun getOpacity() = PixelFormat.TRANSLUCENT
}
