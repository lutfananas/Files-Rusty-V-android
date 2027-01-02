package id.iossettings.skin;

import android.content.Context;
import android.content.res.Configuration;

/** Colours measured from the reference mockup, plus a light counterpart for light mode. */
final class Palette {
    private static final Palette DARK = new Palette(0x4D000000, 0x2EFFFFFF, 0xB3FFFFFF, 0x99FFFFFF, 0xFF8E8684, 0xFF30D158);
    private static final Palette LIGHT = new Palette(0x99FFFFFF, 0x1F000000, 0x99000000, 0x66000000, 0xFFE9E6E5, 0xFF34C759);

    final int card;
    final int divider;
    final int secondaryText;
    final int chevron;
    final int headerTint;
    final int switchOn;

    private Palette(int card, int divider, int secondaryText, int chevron, int headerTint, int switchOn) {
        this.card = card;
        this.divider = divider;
        this.secondaryText = secondaryText;
        this.chevron = chevron;
        this.headerTint = headerTint;
        this.switchOn = switchOn;
    }

    static Palette of(Context context) {
        return isDark(context) ? DARK : LIGHT;
    }

    static boolean isDark(Context context) {
        return (context.getResources().getConfiguration().uiMode & Configuration.UI_MODE_NIGHT_MASK)
                == Configuration.UI_MODE_NIGHT_YES;
    }
}
