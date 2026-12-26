package dev.rugen.android;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.os.Build;
import android.os.IBinder;
import android.os.PowerManager;
import android.util.Log;

/**
 * Keeps the game's process alive and connected while something goes on that
 * must not end when nobody looks: an invite match (the players leave the game
 * to carry the codes) and the files the project's owner sends. Android freezes
 * an app out of sight within seconds. The network itself is the game's
 * (crates/net/src/invite.rs, crates/app/src/admin.rs); this only holds the
 * process.
 */
public final class InviteService extends Service {
    private static final String CHANNEL = "invite";
    private static final int ID = 1;

    /** Longer than any file takes: a lock nobody gave back ends by itself. */
    private static final long AWAKE_MS = 6L * 3600 * 1000;

    private static boolean match;
    /** What is being sent; null: nothing. */
    private static String sending;
    private static PowerManager.WakeLock awake;
    /**
     * It said to Android that it runs. One stopped before that takes the
     * whole game down with it, so until then it is left to stop itself.
     */
    private static boolean up;

    static synchronized void hold(Context c, boolean on) {
        match = on;
        update(c);
    }

    /** Files are on their way (what the notification says), or no longer. */
    static synchronized void send(Context c, String what) {
        boolean same = (what == null) == (sending == null);
        sending = what;
        if (awake == null && what != null) {
            awake = c.getSystemService(PowerManager.class)
                    .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "wugen:send");
            awake.setReferenceCounted(false);
        }
        if (awake != null) {
            if (what != null) {
                awake.acquire(AWAKE_MS);
            } else {
                awake.release();
            }
        }
        if (same && what != null && up) {
            // it runs already: a service may not be started from out of sight
            c.getSystemService(NotificationManager.class).notify(ID, notification(c));
        } else if (!same) {
            update(c);
        }
    }

    private static void update(Context c) {
        Intent i = new Intent(c, InviteService.class);
        try {
            if (match || sending != null) {
                c.startForegroundService(i);
            } else if (up) {
                c.stopService(i);
            }
        } catch (RuntimeException e) {
            // the match works without it while the game is in front
            Log.w("rugen", "invite service", e);
        }
    }

    private static synchronized Notification notification(Context c) {
        c.getSystemService(NotificationManager.class).createNotificationChannel(
                new NotificationChannel(CHANNEL, c.getString(R.string.invite_title),
                        NotificationManager.IMPORTANCE_LOW));
        PendingIntent back = PendingIntent.getActivity(c, 0,
                new Intent(c, RugenActivity.class), PendingIntent.FLAG_IMMUTABLE);
        boolean files = sending != null;
        return new Notification.Builder(c, CHANNEL)
                .setSmallIcon(R.drawable.ic_mono)
                .setContentTitle(c.getString(files ? R.string.sending_title : R.string.invite_title))
                .setContentText(files ? sending : c.getString(R.string.invite_text))
                .setContentIntent(back)
                .setOngoing(true)
                .setOnlyAlertOnce(true)
                .build();
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        Notification n = notification(this);
        try {
            if (Build.VERSION.SDK_INT >= 29) {
                startForeground(ID, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC);
            } else {
                startForeground(ID, n);
            }
            synchronized (InviteService.class) {
                up = true;
                if (!match && sending == null) {
                    stopSelf();
                }
            }
        } catch (RuntimeException e) {
            Log.w("rugen", "invite service", e);
            stopSelf();
        }
        return START_NOT_STICKY;
    }

    @Override
    public void onDestroy() {
        synchronized (InviteService.class) {
            up = false;
        }
        super.onDestroy();
    }

    /** Android 15 ends the service after some hours in the background. */
    @Override
    public void onTimeout(int startId, int fgsType) {
        stopSelf();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }
}
