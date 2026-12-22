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
import android.util.Log;

/**
 * Keeps the game's process alive and connected during an invite match: the
 * players leave the game to carry the codes, and Android freezes an app
 * nobody looks at within seconds. The network itself is the game's
 * (crates/net/src/invite.rs); this only holds the process.
 */
public final class InviteService extends Service {
    private static final String CHANNEL = "invite";
    private static final int ID = 1;

    static void hold(Context c, boolean on) {
        Intent i = new Intent(c, InviteService.class);
        try {
            if (on) {
                c.startForegroundService(i);
            } else {
                c.stopService(i);
            }
        } catch (RuntimeException e) {
            // the match works without it while the game is in front
            Log.w("rugen", "invite service", e);
        }
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        getSystemService(NotificationManager.class).createNotificationChannel(
                new NotificationChannel(CHANNEL, getString(R.string.invite_title),
                        NotificationManager.IMPORTANCE_LOW));
        PendingIntent back = PendingIntent.getActivity(this, 0,
                new Intent(this, RugenActivity.class), PendingIntent.FLAG_IMMUTABLE);
        Notification n = new Notification.Builder(this, CHANNEL)
                .setSmallIcon(R.drawable.ic_mono)
                .setContentTitle(getString(R.string.invite_title))
                .setContentText(getString(R.string.invite_text))
                .setContentIntent(back)
                .setOngoing(true)
                .build();
        try {
            if (Build.VERSION.SDK_INT >= 29) {
                startForeground(ID, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC);
            } else {
                startForeground(ID, n);
            }
        } catch (RuntimeException e) {
            Log.w("rugen", "invite service", e);
            stopSelf();
        }
        return START_NOT_STICKY;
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
