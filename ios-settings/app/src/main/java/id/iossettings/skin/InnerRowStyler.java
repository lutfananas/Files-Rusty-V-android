package id.iossettings.skin;

import android.content.Context;
import android.content.res.ColorStateList;
import android.graphics.Color;
import android.graphics.drawable.Drawable;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.StateListDrawable;
import android.view.View;
import android.view.ViewGroup;
import android.widget.CompoundButton;
import android.widget.ImageView;
import android.widget.TextView;

import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.util.Arrays;
import java.util.List;

/**
 * Applies the look to one bound row of an inner page. These pages use many layouts, so it goes by what a view
 * shows (a card, grey text, the round arrow, a switch) and leaves everything else alone.
 */
final class InnerRowStyler {
    private static final int[] DISABLED = {-android.R.attr.state_enabled};
    private static final List<String> ARROWS = Arrays.asList(
            "coui_jump", "coui_preference_widget_jump", "color_preference_widget_jump", "img_jump");

    private final Palette palette;
    private final float density;
    private final int stockCard;
    private final boolean dropDown;

    private InnerRowStyler(Context context, int layout) {
        palette = Palette.of(context);
        density = context.getResources().getDisplayMetrics().density;
        stockCard = Pages.themeColor(context, "couiColorCardBackground");
        // This layout reuses the arrow's id for an up-down arrow, which says something else.
        dropDown = layout != 0 && layout == Pages.id(context, "jump_menupreference_simple_layout_no_icon_disabled", "layout");
    }

    /** @param layout the preference's layout resource */
    static void style(View row, int layout) throws ReflectiveOperationException {
        InnerRowStyler styler = new InnerRowStyler(row.getContext(), layout);
        try {
            row.getClass().getMethod("refreshCardBg", int.class).invoke(row, styler.palette.card);
        } catch (NoSuchMethodException e) {
            // A category title, footer or custom row. Some paint the flat page colour or contain cards of their own.
            if (Color.alpha(Pages.solidColor(row.getBackground())) == 255) row.setBackground(null);
            styler.recolorCards(row);
        }
        styler.visit(row);
    }

    private void visit(View view) throws ReflectiveOperationException {
        if (view instanceof CompoundButton) {
            recolorSwitch((CompoundButton) view);
        } else if (view instanceof TextView) {
            brightenGreyText((TextView) view);
        } else if (view instanceof ImageView) {
            replaceArrow((ImageView) view);
        } else if (view instanceof ViewGroup) {
            ViewGroup group = (ViewGroup) view;
            for (int i = 0; i < group.getChildCount(); i++) visit(group.getChildAt(i));
        }
    }

    private void recolorCards(View view) {
        if (stockCard != 0 && view.getBackground() != null) recolorCard(view.getBackground().mutate());
        if (view instanceof ViewGroup) {
            ViewGroup group = (ViewGroup) view;
            for (int i = 0; i < group.getChildCount(); i++) recolorCards(group.getChildAt(i));
        }
    }

    private void recolorCard(Drawable drawable) {
        if (drawable instanceof StateListDrawable) { // normal and pressed
            StateListDrawable states = (StateListDrawable) drawable;
            for (int i = 0; i < states.getStateCount(); i++) recolorCard(states.getStateDrawable(i));
        } else if (drawable instanceof GradientDrawable && Pages.solidColor(drawable) == stockCard) {
            ((GradientDrawable) drawable).setColor(palette.card);
        }
    }

    /** ColorOS greys are made for a flat background and are too faint on the gradient. Accent colours stay. */
    private void brightenGreyText(TextView text) {
        if (!text.isEnabled()) return;
        int color = text.getCurrentTextColor();
        int target = palette.secondaryText;
        if ((color & 0xFFFFFF) != (target & 0xFFFFFF) || Color.alpha(color) >= Color.alpha(target)) return;
        int disabled = text.getTextColors().getColorForState(new int[0], color);
        text.setTextColor(new ColorStateList(new int[][] {DISABLED, {}}, new int[] {disabled, target}));
    }

    private void replaceArrow(ImageView image) {
        if (dropDown || image.getId() == View.NO_ID || image.getDrawable() == null || image.getDrawable() instanceof ShapeIcon) return;
        if (image.getId() >>> 24 != 0x7f || !ARROWS.contains(image.getResources().getResourceEntryName(image.getId()))) return;
        image.setImageTintList(null);
        image.setImageDrawable(ShapeIcon.chevron(palette.chevron, density,
                image.getResources().getConfiguration().getLayoutDirection() == View.LAYOUT_DIRECTION_RTL));
    }

    /** Only the first time: a later bind can land in the middle of the switch's own colour animation. */
    private void recolorSwitch(CompoundButton button) throws ReflectiveOperationException {
        Class<?> c = button.getClass();
        while (c != null && !c.getName().equals("com.coui.appcompat.couiswitch.COUISwitch")) c = c.getSuperclass();
        if (c == null) return;
        Field on = c.getDeclaredField("mBarCheckedColor");
        on.setAccessible(true);
        if (on.getInt(button) == palette.switchOn) return;
        on.setInt(button, palette.switchOn);
        if (button.isChecked()) {
            Method paint = c.getDeclaredMethod("setBarColor", int.class);
            paint.setAccessible(true);
            paint.invoke(button, palette.switchOn);
        }
    }
}
