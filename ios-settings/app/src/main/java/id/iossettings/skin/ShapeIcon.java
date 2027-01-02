package id.iossettings.skin;

import android.graphics.Canvas;
import android.graphics.ColorFilter;
import android.graphics.Matrix;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.PixelFormat;
import android.graphics.Rect;
import android.graphics.drawable.Drawable;

/** Draws the white-on-colour menu tiles and the chevron. */
final class ShapeIcon extends Drawable {
    private final Paint tile;
    private final Paint glyphPaint;
    private final Path glyph;
    private final int width;
    private final int height;
    private final float corner;

    private ShapeIcon(Paint tile, Paint glyphPaint, Path glyph, int width, int height, float corner) {
        this.tile = tile;
        this.glyphPaint = glyphPaint;
        this.glyph = glyph;
        this.width = width;
        this.height = height;
        this.corner = corner;
    }

    static ShapeIcon tile(Icons.Icon icon, float density) {
        Paint tile = new Paint(Paint.ANTI_ALIAS_FLAG);
        tile.setColor(icon.color);
        Paint white = new Paint(Paint.ANTI_ALIAS_FLAG);
        white.setColor(0xFFFFFFFF);
        int size = Math.round(30 * density);
        float glyphSize = 21 * density;
        Matrix fit = new Matrix();
        fit.setTranslate(0, 960);
        fit.postScale(glyphSize / 960, glyphSize / 960);
        fit.postTranslate((size - glyphSize) / 2, (size - glyphSize) / 2);
        Path path = SvgPath.parse(icon.path);
        path.transform(fit);
        return new ShapeIcon(tile, white, path, size, size, 7 * density);
    }

    static ShapeIcon chevron(int color, float density, boolean rtl) {
        Paint line = new Paint(Paint.ANTI_ALIAS_FLAG);
        line.setColor(color);
        line.setStyle(Paint.Style.STROKE);
        line.setStrokeWidth(2 * density);
        line.setStrokeCap(Paint.Cap.ROUND);
        line.setStrokeJoin(Paint.Join.ROUND);
        // The space in front of the arrow keeps the row's value text clear of it.
        float w = 16 * density, h = 14 * density, inset = 1.25f * density;
        float tail = w - 7 * density, tip = w - inset;
        Path path = new Path();
        path.moveTo(rtl ? w - tail : tail, inset);
        path.lineTo(rtl ? w - tip : tip, h / 2);
        path.lineTo(rtl ? w - tail : tail, h - inset);
        return new ShapeIcon(null, line, path, Math.round(w), Math.round(h), 0);
    }

    @Override
    public void draw(Canvas canvas) {
        Rect b = getBounds();
        canvas.save();
        canvas.translate(b.left, b.top);
        canvas.scale((float) b.width() / width, (float) b.height() / height);
        if (tile != null) canvas.drawRoundRect(0, 0, width, height, corner, corner, tile);
        canvas.drawPath(glyph, glyphPaint);
        canvas.restore();
    }

    @Override
    public int getIntrinsicWidth() { return width; }

    @Override
    public int getIntrinsicHeight() { return height; }

    @Override
    public void setAlpha(int alpha) {}

    /** ColorOS tints row icons; these already have their final colours. */
    @Override
    public void setColorFilter(ColorFilter filter) {}

    @Override
    public int getOpacity() { return PixelFormat.TRANSLUCENT; }
}
