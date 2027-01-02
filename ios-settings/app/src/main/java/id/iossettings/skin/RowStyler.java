package id.iossettings.skin;

import android.content.Context;
import android.util.Log;
import android.view.View;
import android.view.ViewGroup;
import android.widget.ImageView;
import android.widget.TextView;

/** Applies the look to one bound row. Runs again on every bind, so it must not depend on earlier state. */
final class RowStyler {
    private RowStyler() {}

    static void style(View row, String key) {
        Context context = row.getContext();
        Palette palette = Palette.of(context);
        float density = context.getResources().getDisplayMetrics().density;

        try {
            row.getClass().getMethod("refreshCardBg", int.class).invoke(row, palette.card);
        } catch (NoSuchMethodException e) {
            return; // a header or spacer, not a card row
        } catch (ReflectiveOperationException e) {
            Log.w("iOSSettings", "card colour", e);
        }

        Icons.Icon icon = Icons.get(key);
        ImageView iconView = row.findViewById(android.R.id.icon);
        if (icon != null && iconView != null) {
            int size = Math.round(30 * density);
            ViewGroup.LayoutParams lp = iconView.getLayoutParams();
            if (lp.width != size || lp.height != size) {
                lp.width = size;
                lp.height = size;
                iconView.setLayoutParams(lp);
            }
            iconView.setImageTintList(null);
            iconView.setScaleType(ImageView.ScaleType.FIT_CENTER);
            iconView.setImageDrawable(ShapeIcon.tile(icon, density));
        }

        ImageView jump = find(row, "coui_jump");
        if (jump != null) {
            jump.setImageTintList(null);
            jump.setImageDrawable(ShapeIcon.chevron(palette.chevron, density,
                    row.getLayoutDirection() == View.LAYOUT_DIRECTION_RTL));
        }

        // On other rows coui_statusText1 is a numbered red badge, which keeps its own colours.
        if ("wifi_settings".equals(key) || "bluetooth_settings".equals(key)) {
            TextView status = find(row, "coui_statusText1");
            if (status != null) status.setTextColor(palette.secondaryText);
        }
        TextView summary = row.findViewById(android.R.id.summary);
        if (summary != null) summary.setTextColor(palette.secondaryText);
    }

    private static <T extends View> T find(View row, String name) {
        int id = row.getResources().getIdentifier(name, "id", Hooks.PKG);
        return id == 0 ? null : row.findViewById(id);
    }
}
