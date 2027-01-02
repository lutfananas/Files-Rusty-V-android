package id.iossettings.skin;

import android.app.Activity;
import android.content.Context;
import android.content.ContextWrapper;
import android.content.Intent;
import android.content.res.ColorStateList;
import android.content.res.TypedArray;
import android.graphics.Color;
import android.graphics.drawable.ColorDrawable;
import android.graphics.drawable.Drawable;
import android.graphics.drawable.GradientDrawable;
import android.util.TypedValue;
import android.view.View;
import android.view.ViewGroup;
import android.view.ViewParent;

import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;

import de.robv.android.xposed.XposedHelpers;

/** Decides which inner pages get the look and puts the gradient behind them. */
final class Pages {
    private static final String[] WIZARD_EXTRAS = {"isSetupFlow", "firstRun", "preDeferredSetup", "deferredSetup", "portalSetup"};
    private static final String STYLED = "iosSettingsPage";
    private static final Map<String, Integer> IDS = new ConcurrentHashMap<>();

    private Pages() {}

    /** False for the home page (it has its own hooks) and for pages that are not ordinary full-screen settings. */
    static boolean accepts(Object fragment) {
        String name = fragment.getClass().getName();
        if (name.startsWith(Hooks.HOME) || name.startsWith("com.android.settings.homepage.")) return false;
        if (name.contains(".breathinglight.")) return false; // always black, it previews the light itself

        for (Object f = fragment; f != null; f = XposedHelpers.callMethod(f, "getParentFragment")) {
            if (isA(f.getClass(), "androidx.fragment.app.DialogFragment")) return false; // a panel over another page
        }

        Activity activity = (Activity) XposedHelpers.callMethod(fragment, "getActivity");
        if (activity == null) return false;
        Intent intent = activity.getIntent();
        if (intent != null) {
            for (String extra : WIZARD_EXTRAS) if (intent.getBooleanExtra(extra, false)) return false;
        }
        TypedArray window = activity.obtainStyledAttributes(
                new int[] {android.R.attr.windowIsFloating, android.R.attr.windowIsTranslucent});
        boolean overlay = window.getBoolean(0, false) || window.getBoolean(1, false);
        window.recycle();
        // Some pages are dark in light mode too; their white text would vanish on the light gradient. Judged by the
        // text, because the page colour attribute resolves to white in this ROM's night resources.
        int text = themeColor(activity, "couiColorLabelPrimary");
        return !overlay && text != 0 && Color.luminance(text) > .5f == Palette.isDark(activity);
    }

    static void style(Object fragment) {
        Activity activity = (Activity) XposedHelpers.callMethod(fragment, "getActivity");
        if (XposedHelpers.getAdditionalInstanceField(activity, STYLED) == null) {
            XposedHelpers.setAdditionalInstanceField(activity, STYLED, true);
            activity.getWindow().setBackgroundDrawable(new WallpaperDrawable(Palette.isDark(activity), 0));
        }

        View list = (View) XposedHelpers.callMethod(fragment, "getListView");
        if (list != null) {
            list.setBackground(null);
            clearFlatColors(list);
            Object divider = XposedHelpers.getObjectField(fragment, "mPreferenceItemDecoration");
            if (divider != null) {
                XposedHelpers.callMethod(divider, "setDividerColor", list, Palette.of(activity).divider);
            }
        }
    }

    static boolean isStyled(Context context) {
        while (context instanceof ContextWrapper && !(context instanceof Activity)) {
            context = ((ContextWrapper) context).getBaseContext();
        }
        return context instanceof Activity && XposedHelpers.getAdditionalInstanceField(context, STYLED) != null;
    }

    /** Containers around the list may repeat the flat page colour, which would hide the gradient. */
    private static void clearFlatColors(View list) {
        ViewParent parent = list.getParent();
        while (parent instanceof ViewGroup && ((ViewGroup) parent).getId() != android.R.id.content) {
            ViewGroup group = (ViewGroup) parent;
            if (Color.alpha(solidColor(group.getBackground())) == 255) group.setBackground(null);
            parent = group.getParent();
        }
    }

    /** 0 if the theme does not define it. */
    static int themeColor(Context context, String attr) {
        int id = id(context, attr, "attr");
        TypedValue value = new TypedValue();
        if (id == 0 || !context.getTheme().resolveAttribute(id, value, true)) return 0;
        return value.resourceId != 0 ? context.getColor(value.resourceId) : value.data;
    }

    /** Resource id by name, looked up once: rows ask for the same few while the list scrolls. */
    static int id(Context context, String name, String type) {
        return IDS.computeIfAbsent(type + '/' + name, k -> context.getResources().getIdentifier(name, type, Hooks.PKG));
    }

    /** The one colour a drawable paints, or 0 if it paints none or more than one. */
    static int solidColor(Drawable drawable) {
        if (drawable instanceof ColorDrawable) return ((ColorDrawable) drawable).getColor();
        if (drawable instanceof GradientDrawable) {
            ColorStateList color = ((GradientDrawable) drawable).getColor();
            return color == null ? 0 : color.getDefaultColor();
        }
        return 0;
    }

    private static boolean isA(Class<?> c, String name) {
        for (; c != null; c = c.getSuperclass()) if (c.getName().equals(name)) return true;
        return false;
    }
}
