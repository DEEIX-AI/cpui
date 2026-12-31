package dev.cpui;

import android.Manifest;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.ComponentName;
import android.content.Context;
import android.content.SharedPreferences;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.net.Uri;
import android.os.Build;
import android.service.notification.StatusBarNotification;

import java.util.LinkedHashMap;
import java.util.Map;

/** Android backend for cpui-notify. A CPUI process has one activity and one permission prompt. */
public final class CpuiNotifications {
    private static final String CHANNEL = "dev.cpui.notifications";
    private static final String QUIET = CHANNEL + ".silent";
    private static final int ID = 0x43505549;
    private static final int GRANTED = 0;
    private static final int DENIED = 1;
    private static final int UNDETERMINED = 2;

    private static final Map<String, Notification> pending = new LinkedHashMap<>();
    private static boolean requesting;

    private static native void changed(int state);
    private static native boolean activated(String key);

    private static NotificationManager manager(Context context) {
        return context.getSystemService(NotificationManager.class);
    }

    private static int permission(CpuiActivity activity) {
        boolean enabled = manager(activity).areNotificationsEnabled();
        if (Build.VERSION.SDK_INT >= 33) {
            SharedPreferences prefs = activity.getSharedPreferences(CHANNEL, 0);
            if (!prefs.getBoolean("answered", false)) {
                // Dismissing the prompt may return PERMISSION_DENIED too. Only a grant or
                // the system's rationale after a refusal tells us the user made a choice.
                if (!enabled && !activity.shouldShowRequestPermissionRationale(
                        Manifest.permission.POST_NOTIFICATIONS)) {
                    return UNDETERMINED;
                }
                prefs.edit().putBoolean("answered", true).apply();
            }
        }
        return enabled ? GRANTED : DENIED;
    }

    public static void install(CpuiActivity activity, String name)
            throws PackageManager.NameNotFoundException {
        // Only the app's immutable PendingIntent should be able to deliver a key.
        ComponentName target = new ComponentName(activity, CpuiActivity.NOTIFICATION_TARGET);
        if (activity.getPackageManager().getActivityInfo(target, 0).exported) {
            throw new IllegalStateException("NotificationTarget must be private");
        }
        NotificationManager service = manager(activity);
        service.createNotificationChannel(new NotificationChannel(
                CHANNEL, name, NotificationManager.IMPORTANCE_DEFAULT));
        NotificationChannel quiet = new NotificationChannel(
                QUIET, name + " (silent)", NotificationManager.IMPORTANCE_LOW);
        quiet.setSound(null, null);
        service.createNotificationChannel(quiet);
        changed(permission(activity));
        activity.runOnUiThread(() -> {
            activity.notificationResume = () -> {
                changed(permission(activity));
                deliverTaps(activity);
            };
            deliverTaps(activity);
        });
    }

    // Android resumes the activity after onNewIntent. On a cold launch the first
    // resume can precede install, so drain the same queue from both entry points.
    private static void deliverTaps(CpuiActivity activity) {
        while (activity.notificationKeys != null && !activity.notificationKeys.isEmpty()
                && activated(activity.notificationKeys.element())) {
            activity.notificationKeys.remove();
        }
    }

    public static synchronized void request(CpuiActivity activity) {
        if (Build.VERSION.SDK_INT < 33 || requesting || permission(activity) != UNDETERMINED) {
            return;
        }
        requesting = true;
        activity.runOnUiThread(() -> {
            if (activity.isFinishing() || activity.isDestroyed()) {
                answer(activity);
                return;
            }
            activity.notificationPermission = () -> answer(activity);
            try {
                activity.requestPermissions(new String[]{Manifest.permission.POST_NOTIFICATIONS},
                        CpuiActivity.NOTIFICATIONS);
            } catch (RuntimeException unavailable) {
                answer(activity);
            }
        });
    }

    private static synchronized void answer(CpuiActivity activity) {
        activity.notificationPermission = null;
        requesting = false;
        int state = permission(activity);
        if (state == GRANTED) {
            NotificationManager service = manager(activity);
            for (Map.Entry<String, Notification> entry : pending.entrySet()) {
                try {
                    service.notify(entry.getKey(), ID, entry.getValue());
                } catch (SecurityException revoked) {
                    state = DENIED;
                    break;
                }
            }
        }
        pending.clear();
        changed(state);
    }

    public static synchronized boolean send(CpuiActivity activity, String key, String title,
            String body, boolean silent, boolean inFront) {
        int state = permission(activity);
        changed(state);
        String channel = silent ? QUIET : CHANNEL;
        NotificationManager service = manager(activity);
        if (state == DENIED || service.getNotificationChannel(channel).getImportance()
                == NotificationManager.IMPORTANCE_NONE) {
            return false;
        }
        // A newer send supersedes a pending post, even before the permission callback.
        pending.remove(key);
        if (!inFront && activity.hasWindowFocus()) {
            if (state == UNDETERMINED) {
                request(activity);
            }
            return true;
        }

        // PendingIntent identity ignores extras. Different keys must never open the same item.
        Intent tap = new Intent().setClassName(activity, CpuiActivity.NOTIFICATION_TARGET)
                .setData(new Uri.Builder().scheme("cpui").authority("notification")
                        .appendQueryParameter("key", key).build())
                .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP | Intent.FLAG_ACTIVITY_CLEAR_TOP);
        PendingIntent action = PendingIntent.getActivity(activity, 0, tap,
                PendingIntent.FLAG_IMMUTABLE);
        int icon = activity.getApplicationInfo().icon;
        Notification.Builder builder = new Notification.Builder(activity, channel)
                .setSmallIcon(icon == 0 ? android.R.drawable.ic_dialog_info : icon)
                .setContentTitle(title).setContentIntent(action).setAutoCancel(true);
        if (!body.isEmpty()) {
            builder.setContentText(body).setStyle(new Notification.BigTextStyle().bigText(body));
        }
        if (state == UNDETERMINED) {
            pending.put(key, builder.build());
            request(activity);
        } else {
            service.notify(key, ID, builder.build());
        }
        return true;
    }

    public static synchronized void remove(CpuiActivity activity, String key) {
        pending.remove(key);
        manager(activity).cancel(key, ID);
    }

    public static synchronized void clear(CpuiActivity activity) {
        pending.clear();
        NotificationManager service = manager(activity);
        for (StatusBarNotification item : service.getActiveNotifications()) {
            String channel = item.getNotification().getChannelId();
            if (item.getId() == ID && (CHANNEL.equals(channel) || QUIET.equals(channel))) {
                service.cancel(item.getTag(), ID);
            }
        }
    }
}
