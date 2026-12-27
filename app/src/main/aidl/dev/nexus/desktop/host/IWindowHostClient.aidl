package dev.nexus.desktop.host;

oneway interface IWindowHostClient {
    /** The app in front on a display changed. Null: everything on it was closed. */
    void onAppChanged(int display, @nullable String packageName);
}
