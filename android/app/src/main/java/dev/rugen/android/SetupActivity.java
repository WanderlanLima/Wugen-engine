package dev.rugen.android;

import android.Manifest;
import android.app.Activity;
import android.app.AlertDialog;
import android.content.ActivityNotFoundException;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.content.pm.PackageManager;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.provider.Settings;
import android.util.Log;
import android.widget.Toast;

import java.io.IOException;

/**
 * Runs before the game: asks for the Wugen folder, then starts it. It has a
 * process of its own, because the game's ends with its activity, and because
 * the game's main thread waits for the game's thread and cannot show a
 * question before the game runs. It also shows why the game stopped.
 */
public final class SetupActivity extends Activity {
    /** Ask even when the player said no before. */
    static final String ASK = "ask";
    /** The game stopped with this message. */
    static final String ERROR = "error";

    private static final int PERMISSION = 1;

    private boolean inSettings;

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        String error = getIntent().getStringExtra(ERROR);
        if (error != null) {
            new AlertDialog.Builder(this)
                    .setTitle(R.string.stopped)
                    .setMessage(error)
                    .setPositiveButton(android.R.string.ok, null)
                    .setOnDismissListener(d -> finishAndRemoveTask())
                    .show();
        } else if (Storage.allowed(this)) {
            play();
        } else if (prefs().getBoolean("declined", false)
                && !getIntent().getBooleanExtra(ASK, false)) {
            play();
        } else if (state != null && state.getBoolean("inSettings")) {
            inSettings = true; // onResume goes on
        } else {
            ask();
        }
    }

    @Override
    protected void onSaveInstanceState(Bundle out) {
        super.onSaveInstanceState(out);
        out.putBoolean("inSettings", inSettings);
    }

    private SharedPreferences prefs() {
        return getSharedPreferences("setup", Context.MODE_PRIVATE);
    }

    private void ask() {
        new AlertDialog.Builder(this)
                .setTitle(R.string.folder_title)
                .setMessage(R.string.folder_why)
                .setCancelable(false)
                .setPositiveButton(R.string.folder_allow, (d, w) -> request())
                .setNegativeButton(R.string.not_now, (d, w) -> {
                    prefs().edit().putBoolean("declined", true).apply();
                    play();
                })
                .show();
    }

    private void request() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) {
            requestPermissions(
                    new String[] {Manifest.permission.WRITE_EXTERNAL_STORAGE}, PERMISSION);
            return;
        }
        inSettings = true;
        try {
            startActivity(new Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION,
                    Uri.parse("package:" + getPackageName())));
        } catch (ActivityNotFoundException e) {
            // some systems only have the list of every app
            startActivity(new Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION));
        }
    }

    @Override
    protected void onResume() {
        super.onResume();
        if (inSettings) {
            inSettings = false;
            answered();
        }
    }

    @Override
    public void onRequestPermissionsResult(int request, String[] names, int[] results) {
        if (request != PERMISSION) {
            return;
        }
        boolean denied = results.length > 0 && results[0] != PackageManager.PERMISSION_GRANTED;
        if (denied && !shouldShowRequestPermissionRationale(names[0])) {
            // refused for good: only the app's settings page can change it
            inSettings = true;
            startActivity(new Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                    Uri.parse("package:" + getPackageName())));
            return;
        }
        answered();
    }

    private void answered() {
        if (Storage.allowed(this)) {
            play();
        } else {
            ask();
        }
    }

    private void play() {
        if (!Storage.allowed(this) || prefs().getBoolean("adopted", false)) {
            start();
            return;
        }
        new Thread(() -> {
            try {
                Storage.root(this);
                Storage.adopt(this);
                prefs().edit().putBoolean("adopted", true).apply();
            } catch (IOException e) {
                // tried again on the next launch; nothing was lost
                Log.w("Wugen", "moving the old content", e);
                runOnUiThread(() -> Toast.makeText(this,
                        getString(R.string.adopt_failed, e.getMessage()), Toast.LENGTH_LONG).show());
            }
            runOnUiThread(this::start);
        }, "adopt").start();
    }

    private void start() {
        startActivity(new Intent(this, RugenActivity.class));
        finish();
    }
}
