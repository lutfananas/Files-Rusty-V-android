package de.robv.android.xposed;

public final class XposedHelpers {
    public static Class<?> findClass(String name, ClassLoader loader) { throw new UnsupportedOperationException(); }

    public static XC_MethodHook.Unhook findAndHookMethod(Class<?> cls, String name, Object... typesAndCallback) { throw new UnsupportedOperationException(); }

    public static Object callMethod(Object obj, String name, Object... args) { throw new UnsupportedOperationException(); }

    public static Object callStaticMethod(Class<?> cls, String name, Object... args) { throw new UnsupportedOperationException(); }

    public static Object getObjectField(Object obj, String name) { throw new UnsupportedOperationException(); }

    public static Object getStaticObjectField(Class<?> cls, String name) { throw new UnsupportedOperationException(); }

    public static void setStaticObjectField(Class<?> cls, String name, Object value) { throw new UnsupportedOperationException(); }

    public static Object setAdditionalInstanceField(Object obj, String key, Object value) { throw new UnsupportedOperationException(); }

    public static Object getAdditionalInstanceField(Object obj, String key) { throw new UnsupportedOperationException(); }
}
