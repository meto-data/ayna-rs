/*
 * ayna-kiosk — DEÜ IoT Akıllı Ayna için Chromium'suz kiosk.
 * WebKitGTK (Safari motoru) ile MagicMirror istemcisini tam ekran açar.
 *
 * Derleme:
 *   gcc tools/ayna-kiosk.c -o tools/ayna-kiosk -Wall \
 *     $(pkg-config --cflags --libs gtk+-3.0 webkitgtk-4.1)
 *
 * Kullanım:
 *   tools/ayna-kiosk [URL]        (varsayılan: http://127.0.0.1:8080/)
 *
 * ESC ile kapanır. AYNA_KIOSK_DEBUG=1 ile geliştirici özellikleri açılır.
 */
#include <gtk/gtk.h>
#include <webkit2/webkit2.h>
#include <stdlib.h>

static void on_destroy(GtkWidget *widget, gpointer data) {
    gtk_main_quit();
}

static gboolean on_key(GtkWidget *widget, GdkEventKey *event, gpointer data) {
    /* ESC: kiosku kapat (arkadaki sunucu çalışmaya devam eder). */
    if (event->keyval == GDK_KEY_Escape) {
        gtk_main_quit();
        return TRUE;
    }
    return FALSE;
}

/* Hyprland gibi kompozitörlerde fullscreen durumu harici olaylarla düşebiliyor
 * (odak değişimi, açılış yarışları vb.). Kiosk modunda periyodik olarak
 * fullscreene geri kilitle; AYNA_KIOSK_LOCK_FULLSCREEN=0 ile opt-out edilir. */
static gboolean fullscreen_keepalive(gpointer data) {
    gtk_window_fullscreen(GTK_WINDOW(data));
    return G_SOURCE_CONTINUE;
}

static gboolean fullscreen_later(gpointer data) {
    gtk_window_fullscreen(GTK_WINDOW(data));
    return G_SOURCE_REMOVE;
}

/* Çalışma alanı geri gösterildiğinde Hyprland'in boyama uyanışı ~4 sn
 * sürebiliyor. Periyodik yeniden çizim talebi bu gecikmeyi kısaltır. */
static gboolean redraw_keepalive(gpointer data) {
    gtk_widget_queue_draw(GTK_WIDGET(data));
    return G_SOURCE_CONTINUE;
}

static gboolean on_context_menu(WebKitWebView *view, WebKitContextMenu *menu,
                                GdkEvent *event, WebKitHitTestResult *hit,
                                gpointer data) {
    /* Kiosk modu: sağ tık menüsünü tamamen kapat. */
    return TRUE;
}

int main(int argc, char **argv) {
    const gchar *url = argc > 1 ? argv[1] : "http://127.0.0.1:8080/";
    gboolean debug = g_getenv("AYNA_KIOSK_DEBUG") != NULL;

    /* WebKitGTK'nin DMABUF render yolu bazı sürücü/kompozitör ikililerinde
     * tam ekranı SİYAH boyar (WebKit 2.42+ bilinen sorun). Varsayılan olarak
     * kapat; kullanıcı isterse WEBKIT_DISABLE_DMABUF_RENDERER=0 ile açar. */
    if (!g_getenv("WEBKIT_DISABLE_DMABUF_RENDERER"))
        g_setenv("WEBKIT_DISABLE_DMABUF_RENDERER", "1", TRUE);

    /* Çalışma alanı görünürlükten çıkıp geri döndüğünde WebKit'in GL yüzeyi
     * kopabiliyor (Hyprland'ta teyit: sayfa canlı, ekran siyah). Ayna gibi
     * yarı-durgun bir sayfa için donanım hızlandırmalı kompozisyon terk
     * edilir: yazılım boyaması %100 uyumlu ve kesin çözüm. */
    if (!g_getenv("WEBKIT_DISABLE_COMPOSITING_MODE"))
        g_setenv("WEBKIT_DISABLE_COMPOSITING_MODE", "1", TRUE);

    gtk_init(&argc, &argv);

    GtkWidget *win = gtk_window_new(GTK_WINDOW_TOPLEVEL);
    gtk_window_set_title(GTK_WINDOW(win), "DEÜ Akıllı Ayna");
    gtk_window_set_default_size(GTK_WINDOW(win), 1280, 860);

    WebKitSettings *settings = webkit_settings_new();
    webkit_settings_set_enable_javascript(settings, TRUE);
    webkit_settings_set_enable_smooth_scrolling(settings, TRUE);
    webkit_settings_set_enable_write_console_messages_to_stdout(settings, TRUE);
    webkit_settings_set_enable_developer_extras(settings, debug);
    /* Font Awesome ve ikonların harici fontlarını yükleme izni */
    webkit_settings_set_allow_file_access_from_file_urls(settings, FALSE);

    gboolean windowed = g_getenv("AYNA_KIOSK_WINDOWED") != NULL;

    WebKitWebView *view = WEBKIT_WEB_VIEW(webkit_web_view_new());
    webkit_web_view_set_settings(view, settings);

    gtk_container_add(GTK_CONTAINER(win), GTK_WIDGET(view));

    g_signal_connect(win, "destroy", G_CALLBACK(on_destroy), NULL);
    g_signal_connect(win, "key-press-event", G_CALLBACK(on_key), NULL);
    g_signal_connect(view, "context-menu", G_CALLBACK(on_context_menu), NULL);

    webkit_web_view_load_uri(view, url);

    gtk_widget_show_all(win);
    if (!windowed)
        gtk_window_fullscreen(GTK_WINDOW(win));
    if (!windowed) {
        g_timeout_add(200, fullscreen_later, win);
        g_timeout_add(1200, fullscreen_later, win);
        if (g_getenv("AYNA_KIOSK_LOCK_FULLSCREEN") == NULL
            || g_strcmp0(g_getenv("AYNA_KIOSK_LOCK_FULLSCREEN"), "0") != 0)
            g_timeout_add_seconds(15, fullscreen_keepalive, win);
    }
    /* Yazılım boyamada tam pencere yeniden çizimi pahalı: 3 sn_lik
     * sakin nefes yeterli (Hyprland geri-dönüş uyanması için).
     */
    g_timeout_add(3000, redraw_keepalive, view);
    gtk_main();
    return 0;
}
