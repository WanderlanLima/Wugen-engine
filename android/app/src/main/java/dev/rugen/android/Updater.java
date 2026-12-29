package dev.rugen.android;

import android.app.Activity;
import android.app.AlertDialog;
import android.app.PendingIntent;
import android.content.ActivityNotFoundException;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageInstaller;
import android.content.pm.PackageManager;
import android.net.Uri;
import android.os.Build;
import android.provider.Settings;
import android.util.Log;
import android.widget.ProgressBar;
import android.widget.Toast;

import org.json.JSONException;
import org.json.JSONObject;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.HttpURLConnection;
import java.net.URL;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;

/**
 * Updates from the project's GitHub releases: the workflow puts update.json
 * (versionCode, versionName, size, sha256) beside the APK. The download is
 * checked against it, and Android itself refuses an APK signed by anybody but
 * the installed one's author.
 */
final class Updater {
    static final int ALLOW_INSTALL = 10;

    private static final String BASE =
            "https://github.com/WanderlanLima/Wugen-engine/releases/download/android-latest/";
    private static final long CHECK_EVERY_MS = 60 * 60 * 1000;

    /** Tells the game's menus (from a worker thread). */
    interface Found {
        void version(String name);
    }

    private static final class Release {
        int code;
        String name;
        long size;
        String sha256;
    }

    private final Activity activity;
    private final Found found;
    private volatile Release release;
    private volatile boolean busy;
    private volatile boolean cancelled;
    private long checkedAt;

    Updater(Activity activity, Found found) {
        this.activity = activity;
        this.found = found;
    }

    /** Ask for the latest build; `manual` answers in any case. */
    synchronized void check(boolean manual) {
        if (activity.getPackageName().endsWith(".teste")) {
            // the releases are another app's
            if (manual) {
                toast(activity.getString(R.string.test_build));
            }
            return;
        }
        long now = System.currentTimeMillis();
        if (busy || (!manual && now - checkedAt < CHECK_EVERY_MS)) {
            return;
        }
        checkedAt = now;
        busy = true;
        new Thread(() -> {
            try {
                Release r = fetch();
                if (r.code > installed()) {
                    release = r;
                    found.version(r.name);
                    if (manual) {
                        show();
                    }
                } else if (manual) {
                    toast(activity.getString(R.string.up_to_date));
                }
            } catch (IOException | JSONException e) {
                Log.w("Wugen", "update check", e);
                if (manual) {
                    toast(activity.getString(R.string.update_failed, e.getMessage()));
                }
            } finally {
                busy = false;
            }
        }, "update-check").start();
    }

    @SuppressWarnings("deprecation") // getLongVersionCode needs API 28
    private int installed() throws IOException {
        try {
            return activity.getPackageManager()
                    .getPackageInfo(activity.getPackageName(), 0).versionCode;
        } catch (PackageManager.NameNotFoundException e) {
            throw new IOException(e);
        }
    }

    private static HttpURLConnection open(String file) throws IOException {
        HttpURLConnection c = (HttpURLConnection) new URL(BASE + file).openConnection();
        c.setConnectTimeout(15000);
        c.setReadTimeout(30000);
        c.setUseCaches(false);
        if (c.getResponseCode() != HttpURLConnection.HTTP_OK) {
            int code = c.getResponseCode();
            c.disconnect();
            throw new IOException("HTTP " + code);
        }
        return c;
    }

    private static Release fetch() throws IOException, JSONException {
        HttpURLConnection c = open("update.json");
        try (InputStream in = c.getInputStream()) {
            ByteArrayOutputStream out = new ByteArrayOutputStream();
            Storage.copy(in, out);
            JSONObject j = new JSONObject(new String(out.toByteArray(), StandardCharsets.UTF_8));
            Release r = new Release();
            r.code = j.getInt("versionCode");
            r.name = j.getString("versionName");
            r.size = j.getLong("size");
            r.sha256 = j.getString("sha256");
            return r;
        } finally {
            c.disconnect();
        }
    }

    /** Offer the release found last. */
    void show() {
        Release r = release;
        if (r == null) {
            return;
        }
        activity.runOnUiThread(() -> {
            if (activity.isFinishing()) {
                return;
            }
            new AlertDialog.Builder(activity)
                    .setTitle(R.string.update_title)
                    .setMessage(activity.getString(
                            R.string.update_text, r.name, (r.size + (1 << 19)) >> 20))
                    .setPositiveButton(R.string.update_now, (d, w) -> begin())
                    .setNegativeButton(R.string.not_now, null)
                    .show();
        });
    }

    private void begin() {
        if (activity.getPackageManager().canRequestPackageInstalls()) {
            download();
            return;
        }
        toast(activity.getString(R.string.allow_install));
        try {
            activity.startActivityForResult(new Intent(
                    Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                    Uri.parse("package:" + activity.getPackageName())), ALLOW_INSTALL);
        } catch (ActivityNotFoundException e) {
            toast(activity.getString(R.string.update_failed, e.getMessage()));
        }
    }

    /** Back from the settings page {@link #begin} opened. */
    void installAllowed() {
        if (activity.getPackageManager().canRequestPackageInstalls()) {
            download();
        }
    }

    private void download() {
        Release r = release;
        if (r == null || busy) {
            return;
        }
        busy = true;
        cancelled = false;
        ProgressBar bar = new ProgressBar(
                activity, null, android.R.attr.progressBarStyleHorizontal);
        bar.setMax(1000);
        int pad = (int) (24 * activity.getResources().getDisplayMetrics().density);
        bar.setPadding(pad, pad, pad, pad);
        AlertDialog dialog = new AlertDialog.Builder(activity)
                .setTitle(activity.getString(R.string.downloading, r.name))
                .setView(bar)
                .setCancelable(false)
                .setNegativeButton(android.R.string.cancel, (d, w) -> cancelled = true)
                .show();
        new Thread(() -> {
            File apk = new File(activity.getCacheDir(), "update.apk");
            try {
                save(r, apk, bar);
                if (!cancelled) {
                    install(apk);
                }
            } catch (IOException | NoSuchAlgorithmException | RuntimeException e) {
                Log.w("Wugen", "update", e);
                if (!cancelled) {
                    toast(activity.getString(R.string.update_failed, e.getMessage()));
                }
            } finally {
                apk.delete();
                busy = false;
                activity.runOnUiThread(() -> {
                    if (!activity.isDestroyed()) {
                        dialog.dismiss();
                    }
                });
            }
        }, "update").start();
    }

    private void save(Release r, File apk, ProgressBar bar)
            throws IOException, NoSuchAlgorithmException {
        MessageDigest sha = MessageDigest.getInstance("SHA-256");
        HttpURLConnection c = open("wugen-android.apk");
        long done = 0;
        try (InputStream in = c.getInputStream(); OutputStream out = new FileOutputStream(apk)) {
            byte[] buf = new byte[1 << 16];
            for (int n; !cancelled && (n = in.read(buf)) > 0; ) {
                done += n;
                if (done > r.size) {
                    break; // not the file the release describes
                }
                out.write(buf, 0, n);
                sha.update(buf, 0, n);
                bar.setProgress((int) (done * 1000 / r.size));
            }
        } finally {
            c.disconnect();
        }
        if (cancelled) {
            return;
        }
        StringBuilder hex = new StringBuilder();
        for (byte b : sha.digest()) {
            hex.append(String.format("%02x", b));
        }
        if (done != r.size || !hex.toString().equalsIgnoreCase(r.sha256)) {
            throw new IOException(activity.getString(R.string.bad_download));
        }
    }

    /** Hand the APK to the system, which asks the player to confirm. */
    private void install(File apk) throws IOException {
        PackageInstaller installer = activity.getPackageManager().getPackageInstaller();
        PackageInstaller.SessionParams params = new PackageInstaller.SessionParams(
                PackageInstaller.SessionParams.MODE_FULL_INSTALL);
        params.setAppPackageName(activity.getPackageName());
        int id = installer.createSession(params);
        try (PackageInstaller.Session session = installer.openSession(id)) {
            try (InputStream in = new FileInputStream(apk);
                    OutputStream out = session.openWrite("wugen.apk", 0, apk.length())) {
                Storage.copy(in, out);
                session.fsync(out);
            }
            // the installer adds its answer to the intent: it must be mutable
            int flags = PendingIntent.FLAG_UPDATE_CURRENT
                    | (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S
                            ? PendingIntent.FLAG_MUTABLE : 0);
            session.commit(PendingIntent.getBroadcast(activity, id,
                    new Intent(activity, Result.class), flags).getIntentSender());
        } catch (IOException | RuntimeException e) {
            installer.abandonSession(id);
            throw e;
        }
    }

    private void toast(String text) {
        activity.runOnUiThread(() -> Toast.makeText(activity, text, Toast.LENGTH_LONG).show());
    }

    /** The installer's answer (not exported: only the system sends it). */
    public static final class Result extends BroadcastReceiver {
        @Override
        @SuppressWarnings("deprecation") // the typed getter needs API 33
        public void onReceive(Context context, Intent intent) {
            int status = intent.getIntExtra(
                    PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE);
            switch (status) {
                case PackageInstaller.STATUS_PENDING_USER_ACTION:
                    Intent confirm = intent.getParcelableExtra(Intent.EXTRA_INTENT);
                    if (confirm != null) {
                        context.startActivity(confirm.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
                    }
                    break;
                case PackageInstaller.STATUS_SUCCESS:
                case PackageInstaller.STATUS_FAILURE_ABORTED:
                    break;
                case PackageInstaller.STATUS_FAILURE_CONFLICT:
                case PackageInstaller.STATUS_FAILURE_INCOMPATIBLE:
                    // an APK signed with another key
                    Toast.makeText(context, R.string.other_key, Toast.LENGTH_LONG).show();
                    break;
                default:
                    Toast.makeText(context, context.getString(R.string.update_failed,
                            intent.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE)),
                            Toast.LENGTH_LONG).show();
            }
        }
    }
}
