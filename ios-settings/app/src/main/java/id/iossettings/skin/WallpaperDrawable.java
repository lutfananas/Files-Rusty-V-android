package id.iossettings.skin;

import android.graphics.Canvas;
import android.graphics.ColorFilter;
import android.graphics.ComposeShader;
import android.graphics.LinearGradient;
import android.graphics.Paint;
import android.graphics.PixelFormat;
import android.graphics.PorterDuff;
import android.graphics.Rect;
import android.graphics.Shader;
import android.graphics.drawable.Drawable;

/** The soft grey, copper and plum backdrop: one vertical gradient per edge, blended across the width. */
final class WallpaperDrawable extends Drawable {
    private static final float[] STOPS = {0f, .15f, .30f, .45f, .58f, .70f, .80f, .90f, 1f};
    private static final int[] DARK_LEFT = {0xFF949494, 0xFF9C8F8D, 0xFFA4837A, 0xFFAA7864, 0xFFAE765D, 0xFF8C7065, 0xFF5E5B64, 0xFF4B4A58, 0xFF363544};
    private static final int[] DARK_RIGHT = {0xFF999190, 0xFF9B8B88, 0xFFA07E74, 0xFF9E6F65, 0xFF7C5C5F, 0xFF64555A, 0xFF584E58, 0xFF4D4755, 0xFF3A3745};
    private static final int[] LIGHT_LEFT = {0xFFEDEDEE, 0xFFEFEAE9, 0xFFF1E4DF, 0xFFF3DED4, 0xFFF4DCD0, 0xFFEADCD8, 0xFFDEDBE2, 0xFFD8D7E1, 0xFFD3D2DF};
    private static final int[] LIGHT_RIGHT = {0xFFEEEBEB, 0xFFEFE8E6, 0xFFF0E2DD, 0xFFEFDAD5, 0xFFE6D8DA, 0xFFE0D8DC, 0xFFDCD8DE, 0xFFD8D5DE, 0xFFD4D2DC};

    private final Paint left = new Paint(Paint.DITHER_FLAG);
    private final Paint right = new Paint(Paint.DITHER_FLAG);
    private final boolean dark;
    private final int fullHeight;

    /** @param fullHeight height of the whole gradient when only its top part is shown, or 0 to fit the bounds */
    WallpaperDrawable(boolean dark, int fullHeight) {
        this.dark = dark;
        this.fullHeight = fullHeight;
    }

    @Override
    protected void onBoundsChange(Rect b) {
        float bottom = b.top + (fullHeight > 0 ? fullHeight : b.height());
        left.setShader(new LinearGradient(0, b.top, 0, bottom, dark ? DARK_LEFT : LIGHT_LEFT, STOPS, Shader.TileMode.CLAMP));
        right.setShader(new ComposeShader(
                new LinearGradient(0, b.top, 0, bottom, dark ? DARK_RIGHT : LIGHT_RIGHT, STOPS, Shader.TileMode.CLAMP),
                new LinearGradient(b.left, 0, b.right, 0, 0x00000000, 0xFF000000, Shader.TileMode.CLAMP),
                PorterDuff.Mode.DST_IN));
    }

    @Override
    public void draw(Canvas canvas) {
        canvas.drawRect(getBounds(), left);
        canvas.drawRect(getBounds(), right);
    }

    @Override
    public void setAlpha(int alpha) {}

    @Override
    public void setColorFilter(ColorFilter filter) {}

    @Override
    public int getOpacity() {
        return PixelFormat.OPAQUE;
    }
}
