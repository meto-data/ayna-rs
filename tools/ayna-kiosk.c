/*
 * ayna-kiosk — DEÜ IoT Akıllı Ayna için Chromium'suz kiosk.
 * WebKitGTK ile MagicMirror istemcisini tam ekran açar.
 *
 * Derleme:
 *   gcc tools/ayna-kiosk.c -o tools/ayna-kiosk -Wall \
 *     $(pkg-config --cflags --libs gtk+-3.0 webkit2gtk-4.1)
 *
 * Kullanım:
 *   tools/ayna-kiosk [URL]        (varsayılan: http://127.0.0.1:8080/)
 *
 * ESC ile kapanır. AYNA_KIOSK_DEBUG=1 ile geliştirici özellikleri ve konsol logları açılır.
 */
#include <gtk/gtk.h>
#include <glib-unix.h>
#include <webkit2/webkit2.h>
#include <cairo/cairo.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>

typedef struct {
    GtkWidget *win;
    WebKitWebView *view;
    gchar *url;
    gchar *snap_path;
    gchar *snap_tmp;
    gboolean snap_inflight;
    guint sig_id;
    guint fs_timer1;
    guint fs_timer2;
    guint fs_keep_id;
    guint redraw_id;
    guint reload_id;
} KioskApp;

static void clear_source(guint *id) {
    if (id && *id > 0) {
        g_source_remove(*id);
        *id = 0;
    }
}

static void on_snapshot_ready(GObject *src, GAsyncResult *res, gpointer user_data) {
    KioskApp *app = (KioskApp *)user_data;
    GError *err = NULL;
    cairo_surface_t *surface = webkit_web_view_get_snapshot_finish(WEBKIT_WEB_VIEW(src), res, &err);
    if (app) app->snap_inflight = FALSE;
    if (!surface) {
        if (err) {
            g_warning("ayna-kiosk snapshot error: %s", err->message);
            g_error_free(err);
        }
        return;
    }
    if (app && app->snap_tmp && app->snap_path) {
        cairo_status_t st = cairo_surface_write_to_png(surface, app->snap_tmp);
        if (st == CAIRO_STATUS_SUCCESS) {
            rename(app->snap_tmp, app->snap_path);
        }
    }
    cairo_surface_destroy(surface);
}

static gboolean on_snapshot_signal(gpointer user_data) {
    KioskApp *app = (KioskApp *)user_data;
    if (!app || !app->view || app->snap_inflight) {
        return G_SOURCE_CONTINUE;
    }
    app->snap_inflight = TRUE;
    webkit_web_view_get_snapshot(
        app->view,
        WEBKIT_SNAPSHOT_REGION_VISIBLE,
        WEBKIT_SNAPSHOT_OPTIONS_NONE,
        NULL,
        on_snapshot_ready,
        app
    );
    return G_SOURCE_CONTINUE;
}

static gboolean reload_after_crash(gpointer user_data) {
    KioskApp *app = (KioskApp *)user_data;
    if (app) {
        app->reload_id = 0;
        if (app->view && app->url) {
            webkit_web_view_load_uri(app->view, app->url);
        }
    }
    return G_SOURCE_REMOVE;
}

static gboolean on_web_process_terminated(WebKitWebView *view,
                                          WebKitWebProcessTerminationReason reason,
                                          gpointer user_data) {
    KioskApp *app = (KioskApp *)user_data;
    g_warning("ayna-kiosk: WebKitWebProcess sonlandi (neden=%d); 1.5 sn sonra yeniden yukleniyor", (int)reason);
    if (app && app->reload_id == 0) {
        app->reload_id = g_timeout_add(1500, reload_after_crash, app);
    }
    return TRUE;
}

static void on_realize(GtkWidget *widget, gpointer user_data) {
    GdkWindow *gdk_win = gtk_widget_get_window(widget);
    if (!gdk_win) return;
    GdkDisplay *display = gdk_window_get_display(gdk_win);
    if (!display) return;
    GdkCursor *blank = gdk_cursor_new_from_name(display, "none");
    if (blank) {
        gdk_window_set_cursor(gdk_win, blank);
        g_object_unref(blank);
    }
}

static void on_destroy(GtkWidget *widget, gpointer user_data) {
    KioskApp *app = (KioskApp *)user_data;
    if (app) {
        clear_source(&app->sig_id);
        clear_source(&app->fs_timer1);
        clear_source(&app->fs_timer2);
        clear_source(&app->fs_keep_id);
        clear_source(&app->redraw_id);
        clear_source(&app->reload_id);
        app->view = NULL;
        app->win = NULL;
    }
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

static gboolean fullscreen_keepalive(gpointer data) {
    KioskApp *app = (KioskApp *)data;
    if (app && app->win) gtk_window_fullscreen(GTK_WINDOW(app->win));
    return G_SOURCE_CONTINUE;
}

static gboolean fullscreen_later(gpointer data) {
    KioskApp *app = (KioskApp *)data;
    if (app && app->win) gtk_window_fullscreen(GTK_WINDOW(app->win));
    return G_SOURCE_REMOVE;
}

static gboolean redraw_keepalive(gpointer data) {
    KioskApp *app = (KioskApp *)data;
    if (app && app->view) gtk_widget_queue_draw(GTK_WIDGET(app->view));
    return G_SOURCE_CONTINUE;
}

static gboolean on_context_menu(WebKitWebView *view, WebKitContextMenu *menu,
                                GdkEvent *event, WebKitHitTestResult *hit,
                                gpointer data) {
    return TRUE;
}

int main(int argc, char **argv) {
    const gchar *url = argc > 1 ? argv[1] : "http://127.0.0.1:8080/";
    gboolean debug = g_getenv("AYNA_KIOSK_DEBUG") != NULL;
    const gchar *hypr = g_getenv("HYPRLAND_INSTANCE_SIGNATURE");
    gboolean is_hyprland = (hypr != NULL && hypr[0] != '\0');

    /* DMABUF / yazılım kompozisyon geçici çözümü YALNIZCA Hyprland üzerinde
     * zorlanır; Raspberry Pi / Wayfire / X11 üzerinde GPU hızlandırması açık kalır. */
    if (is_hyprland) {
        if (!g_getenv("WEBKIT_DISABLE_DMABUF_RENDERER"))
            g_setenv("WEBKIT_DISABLE_DMABUF_RENDERER", "1", TRUE);
        if (!g_getenv("WEBKIT_DISABLE_COMPOSITING_MODE"))
            g_setenv("WEBKIT_DISABLE_COMPOSITING_MODE", "1", TRUE);
    }

    gtk_init(&argc, &argv);

    KioskApp app = {0};
    app.url = g_strdup(url);
    const gchar *rt_dir = g_getenv("XDG_RUNTIME_DIR");
    if (rt_dir && rt_dir[0] != '\0' && g_file_test(rt_dir, G_FILE_TEST_IS_DIR)) {
        app.snap_path = g_build_filename(rt_dir, "ayna_kiosk_snapshot.png", NULL);
        app.snap_tmp  = g_build_filename(rt_dir, "ayna_kiosk_snapshot.png.tmp", NULL);
    } else {
        app.snap_path = g_strdup("/tmp/ayna_kiosk_snapshot.png");
        app.snap_tmp  = g_strdup("/tmp/ayna_kiosk_snapshot.png.tmp");
    }

    /* Bellek optimizasyonu: belge görüntüleyici önbellek modeli + bellek basıncı eşiği */
    WebKitMemoryPressureSettings *mp = webkit_memory_pressure_settings_new();
    webkit_memory_pressure_settings_set_memory_limit(mp, 320);
    webkit_memory_pressure_settings_set_strict_threshold(mp, 0.90);
    webkit_memory_pressure_settings_set_conservative_threshold(mp, 0.75);
    webkit_memory_pressure_settings_set_kill_threshold(mp, 1.0);
    webkit_memory_pressure_settings_set_poll_interval(mp, 10.0);
    webkit_website_data_manager_set_memory_pressure_settings(mp);
    webkit_memory_pressure_settings_free(mp);
    WebKitWebContext *ctx = webkit_web_context_get_default();
    webkit_web_context_set_cache_model(ctx, WEBKIT_CACHE_MODEL_DOCUMENT_VIEWER);

    app.win = gtk_window_new(GTK_WINDOW_TOPLEVEL);
    gtk_window_set_title(GTK_WINDOW(app.win), "DEÜ Akıllı Ayna");
    gtk_window_set_default_size(GTK_WINDOW(app.win), 1280, 860);

    WebKitSettings *settings = webkit_settings_new();
    webkit_settings_set_enable_javascript(settings, TRUE);
    webkit_settings_set_enable_smooth_scrolling(settings, TRUE);
    webkit_settings_set_enable_write_console_messages_to_stdout(settings, debug);
    webkit_settings_set_enable_developer_extras(settings, debug);
    webkit_settings_set_allow_file_access_from_file_urls(settings, FALSE);

    gboolean windowed = g_getenv("AYNA_KIOSK_WINDOWED") != NULL;

    app.view = WEBKIT_WEB_VIEW(webkit_web_view_new());
    webkit_web_view_set_settings(app.view, settings);
    g_object_unref(settings);

    gtk_container_add(GTK_CONTAINER(app.win), GTK_WIDGET(app.view));

    g_signal_connect(app.win, "realize", G_CALLBACK(on_realize), &app);
    g_signal_connect(app.win, "destroy", G_CALLBACK(on_destroy), &app);
    g_signal_connect(app.win, "key-press-event", G_CALLBACK(on_key), &app);
    g_signal_connect(app.view, "context-menu", G_CALLBACK(on_context_menu), &app);
    g_signal_connect(app.view, "web-process-terminated", G_CALLBACK(on_web_process_terminated), &app);
    app.sig_id = g_unix_signal_add(SIGUSR1, on_snapshot_signal, &app);

    webkit_web_view_load_uri(app.view, app.url);

    gtk_widget_show_all(app.win);
    if (!windowed) {
        gtk_window_fullscreen(GTK_WINDOW(app.win));
        app.fs_timer1 = g_timeout_add(200, fullscreen_later, &app);
        app.fs_timer2 = g_timeout_add(1200, fullscreen_later, &app);
        if (is_hyprland && (g_getenv("AYNA_KIOSK_LOCK_FULLSCREEN") == NULL
            || g_strcmp0(g_getenv("AYNA_KIOSK_LOCK_FULLSCREEN"), "0") != 0)) {
            app.fs_keep_id = g_timeout_add_seconds(15, fullscreen_keepalive, &app);
        }
    }
    if (is_hyprland) {
        app.redraw_id = g_timeout_add(3000, redraw_keepalive, &app);
    }

    gtk_main();

    g_free(app.url);
    g_free(app.snap_path);
    g_free(app.snap_tmp);
    return 0;
}
