package id.iossettings.skin;

import android.app.Activity;
import android.graphics.Color;
import android.graphics.drawable.ColorDrawable;
import android.os.Bundle;
import android.view.View;
import android.view.ViewGroup;

import de.robv.android.xposed.IXposedHookLoadPackage;
import de.robv.android.xposed.XC_MethodHook;
import de.robv.android.xposed.XposedBridge;
import de.robv.android.xposed.XposedHelpers;
import de.robv.android.xposed.callbacks.XC_LoadPackage;

/**
 * Restyles the home page of ColorOS Settings and the pages behind it. Only views are touched after Settings has built them;
 * preferences, intents, order and click handling stay as they are.
 *
 * Every hook is installed and run on its own, so one that no longer fits a later ROM is logged and
 * skipped instead of crashing Settings.
 */
public final class Hooks implements IXposedHookLoadPackage {
    static final String PKG = "com.android.settings";
    static final String HOME = "com.oplus.settings.feature.homepage.";
    private static final String IS_HOME = "iosSettingsHome";
    private static final String IS_INNER = "iosSettingsInner";

    @Override
    public void handleLoadPackage(XC_LoadPackage.LoadPackageParam lp) {
        if (!PKG.equals(lp.packageName)) return;
        ClassLoader cl = lp.classLoader;

        install("background", () -> XposedHelpers.findAndHookMethod(
                cls(HOME + "OplusSettingsHomepageActivity", cl), "onCreate", Bundle.class, after(p -> {
                    Activity activity = (Activity) p.thisObject;
                    if (isNormalHome(activity)) activity.getWindow().setBackgroundDrawable(new WallpaperDrawable(Palette.isDark(activity), 0));
                })));

        install("adapter", () -> XposedHelpers.findAndHookMethod(
                cls("com.android.settings.homepage.TopLevelSettings", cl), "onCreateAdapter",
                cls("androidx.preference.PreferenceScreen", cl), after(p -> {
                    // Simple mode has its own subclass and keeps its stock look.
                    if (p.thisObject.getClass().getName().equals(HOME + "OplusTopLevelSettings")) {
                        XposedHelpers.setAdditionalInstanceField(p.getResult(), IS_HOME, true);
                    }
                })));

        install("list", () -> XposedHelpers.findAndHookMethod(
                cls(HOME + "OplusTopLevelSettings", cl), "onViewCreated", View.class, Bundle.class, after(p -> {
                    if (!p.thisObject.getClass().getName().equals(HOME + "OplusTopLevelSettings")) return;
                    View list = (View) XposedHelpers.callMethod(p.thisObject, "getListView");
                    if (list == null) return;
                    list.setBackground(null);
                    Object divider = XposedHelpers.getObjectField(p.thisObject, "mPreferenceItemDecoration");
                    if (divider != null) {
                        XposedHelpers.callMethod(divider, "setDividerColor", list, Palette.of(list.getContext()).divider);
                    }
                })));

        install("rows", () -> XposedHelpers.findAndHookMethod(
                cls("androidx.preference.PreferenceGroupAdapter", cl), "onBindViewHolder",
                cls("androidx.preference.PreferenceViewHolder", cl), int.class, after(p -> {
                    boolean inner = XposedHelpers.getAdditionalInstanceField(p.thisObject, IS_INNER) != null;
                    if (!inner && XposedHelpers.getAdditionalInstanceField(p.thisObject, IS_HOME) == null) return;
                    Object preference = XposedHelpers.callMethod(p.thisObject, "getItem", p.args[1]);
                    if (preference == null) return;
                    View row = (View) XposedHelpers.getObjectField(p.args[0], "itemView");
                    if (inner) {
                        InnerRowStyler.style(row, (int) XposedHelpers.callMethod(preference, "getLayoutResource"));
                    } else {
                        RowStyler.style(row, (String) XposedHelpers.callMethod(preference, "getKey"));
                    }
                })));

        installHeader(cl);
        installInnerPages(cl);
    }

    /** Nearly every page inside Settings is a SettingsBaseFragment, so these few hooks reach all of them. */
    private static void installInnerPages(ClassLoader cl) {
        Class<?> appBar = cls("com.google.android.material.appbar.COUIAppBarLayout", cl);
        Class<?> blur = cls("com.coui.appcompat.toolbar.AppBarBlurHelper", cl);
        Class<?> base = cls("com.oplus.settings.SettingsBaseFragment", cl);

        install("inner rows", () -> XposedHelpers.findAndHookMethod(
                cls("androidx.preference.PreferenceFragmentCompat", cl), "bindPreferences", after(p -> {
                    if (!base.isInstance(p.thisObject) || !Pages.accepts(p.thisObject)) return;
                    Object list = XposedHelpers.callMethod(p.thisObject, "getListView");
                    Object adapter = list == null ? null : XposedHelpers.callMethod(list, "getAdapter");
                    if (adapter != null) XposedHelpers.setAdditionalInstanceField(adapter, IS_INNER, true);
                })));

        // Twice, because some pages set their background again between the two. Both run before the first frame.
        Body page = p -> {
            if (!Pages.accepts(p.thisObject)) return;
            Pages.style(p.thisObject);
            Activity activity = (Activity) XposedHelpers.callMethod(p.thisObject, "getActivity");
            tintHeaders(activity.findViewById(android.R.id.content), appBar, blur);
        };
        install("inner page", () -> XposedHelpers.findAndHookMethod(base, "onViewCreated", View.class, Bundle.class, after(page)));
        install("inner page resume", () -> XposedHelpers.findAndHookMethod(base, "onResume", after(page)));

        String about = "com.oplus.settings.feature.deviceinfo.aboutphone.";
        install("about picture", () -> XposedHelpers.findAndHookMethod(
                cls(about + "DeviceInfoFragment", cl), "setupDeviceInfoListBackground", View.class, after(p -> {
                    if (!Pages.accepts(p.thisObject)) return;
                    View picture = (View) XposedHelpers.getObjectField(p.thisObject, "mDeviceInfoListBgImage");
                    if (picture != null) picture.setVisibility(View.GONE);
                })));
        install("search highlight", () -> XposedHelpers.findAndHookMethod(
                cls(about + "OplusHighlightablePreferenceGroupAdapter$CardBackgroundHighlightable", cl),
                "onUpdateBackgroundColor", int.class, before(p -> {
                    // The flash after a search ends on the stock card colour; end on ours instead.
                    View card = (View) XposedHelpers.getObjectField(p.thisObject, "mView");
                    if (Pages.isStyled(card.getContext())
                            && (int) p.args[0] == Pages.themeColor(card.getContext(), "couiColorCardBackground")) {
                        p.args[0] = Palette.of(card.getContext()).card;
                    }
                })));
    }

    private static void tintHeaders(View view, Class<?> appBar, Class<?> blur) {
        if (appBar.isInstance(view)) {
            if (XposedHelpers.getAdditionalInstanceField(view, IS_INNER) != null) return;
            XposedHelpers.setAdditionalInstanceField(view, IS_INNER, true);
            XposedHelpers.callStaticMethod(blur, "refreshGradientBlurConfig", view); // the page set it up before we knew it
        } else if (view instanceof ViewGroup) {
            ViewGroup group = (ViewGroup) view;
            for (int i = 0; i < group.getChildCount(); i++) tintHeaders(group.getChildAt(i), appBar, blur);
        }
    }

    /** The header blurs the rows that scroll under it and tints them with the page colour, black by default. */
    private static void installHeader(ClassLoader cl) {
        install("header", () -> {
            Class<?> impl = cls(HOME + "HomepageImpl", cl);
            XposedHelpers.findAndHookMethod(impl, "setupHomepageGradientBlur", before(p -> {
                Object appBar = XposedHelpers.getObjectField(p.thisObject, "mAppBarLayout");
                if (appBar != null) XposedHelpers.setAdditionalInstanceField(appBar, IS_HOME, true);
            }));
            XposedHelpers.findAndHookMethod(impl, "syncHomepageAppBarShellBackground", after(p -> {
                // With blur switched off Settings paints the header a flat colour; continue the gradient instead.
                View appBar = (View) XposedHelpers.getObjectField(p.thisObject, "mAppBarLayout");
                if (appBar != null && appBar.getBackground() instanceof ColorDrawable) {
                    appBar.setBackground(gradientTop(appBar));
                }
            }));

            Class<?> blur = cls("com.coui.appcompat.toolbar.AppBarBlurHelper", cl);
            XposedHelpers.findAndHookMethod(blur, "applyGradientBlurBackgroundAppBar",
                    cls("com.google.android.material.appbar.COUIAppBarLayout", cl), new XC_MethodHook() {
                        private static final String TINT = "gradientBlurBgColor";
                        private final ThreadLocal<Object[]> saved = new ThreadLocal<>();

                        @Override
                        protected void beforeHookedMethod(MethodHookParam p) {
                            guard(() -> {
                                saved.remove();
                                View appBar = (View) p.args[0];
                                if (XposedHelpers.getAdditionalInstanceField(appBar, IS_HOME) == null
                                        && XposedHelpers.getAdditionalInstanceField(appBar, IS_INNER) == null) return;
                                // Shared with every other page, so it is put back right after this call.
                                Object old = XposedHelpers.getStaticObjectField(blur, TINT);
                                XposedHelpers.setStaticObjectField(blur, TINT, Palette.of(appBar.getContext()).headerTint);
                                saved.set(new Object[] {old});
                            });
                        }

                        @Override
                        protected void afterHookedMethod(MethodHookParam p) {
                            guard(() -> {
                                Object[] old = saved.get();
                                if (old != null) XposedHelpers.setStaticObjectField(blur, TINT, old[0]);
                                saved.remove();
                                View appBar = (View) p.args[0];
                                if (XposedHelpers.getAdditionalInstanceField(appBar, IS_INNER) != null
                                        && Color.alpha(Pages.solidColor(appBar.getBackground())) == 255) {
                                    appBar.setBackground(gradientTop(appBar)); // blur is off
                                }
                            });
                        }
                    });
        });
    }

    /** The top of the page gradient, for a header that cannot be transparent. */
    private static WallpaperDrawable gradientTop(View header) {
        int height = header.getRootView().getHeight();
        if (height == 0) height = header.getResources().getDisplayMetrics().heightPixels;
        return new WallpaperDrawable(Palette.isDark(header.getContext()), height);
    }

    private static boolean isNormalHome(Activity activity) {
        Object impl = XposedHelpers.callMethod(activity, "getHomePageImpl");
        return impl != null && impl.getClass().getName().equals(HOME + "HomepageImpl");
    }

    private static Class<?> cls(String name, ClassLoader cl) {
        return XposedHelpers.findClass(name, cl);
    }

    private interface Body { void run(XC_MethodHook.MethodHookParam p) throws Throwable; }

    private interface Block { void run() throws Throwable; }

    private static void install(String name, Block block) {
        try {
            block.run();
        } catch (Throwable t) {
            XposedBridge.log("iOS Settings: hook '" + name + "' does not fit this ROM, skipped");
            XposedBridge.log(t);
        }
    }

    private static void guard(Block block) {
        try {
            block.run();
        } catch (Throwable t) {
            XposedBridge.log(t);
        }
    }

    private static XC_MethodHook after(Body body) {
        return new XC_MethodHook() {
            @Override
            protected void afterHookedMethod(MethodHookParam p) { guard(() -> body.run(p)); }
        };
    }

    private static XC_MethodHook before(Body body) {
        return new XC_MethodHook() {
            @Override
            protected void beforeHookedMethod(MethodHookParam p) { guard(() -> body.run(p)); }
        };
    }
}
