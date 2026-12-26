package io.github.georgexie2333.usque

import android.app.Service
import android.content.Intent
import android.os.IBinder
import androidx.core.content.ContextCompat

/**
 * Started-only lifetime for an admitted VPN session, in the same :vpn process.
 * On Android 17, interface removal can unbind the dead VpnService before
 * ActivityManager schedules its sticky restart. This record has no system
 * binding, TUN, notification, credentials or work of its own.
 */
class VpnSessionService : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(
        intent: Intent?,
        flags: Int,
        startId: Int,
    ): Int {
        if (intent != null) return START_STICKY
        // One system-delivered restart only. UsqueVpnService rechecks consent,
        // the recovery fence and the current account before accepting it.
        if (!stopSelfResult(startId)) return START_NOT_STICKY
        if (AndroidPolicyStore.recovery(this).recoveryProfile(UsqueVpnService.RECOVERY_PROFILE) != null) {
            try {
                ContextCompat.startForegroundService(
                    this,
                    Intent(this, UsqueVpnService::class.java).setAction(UsqueVpnService.ACTION_RECOVER_SESSION),
                )
            } catch (_: IllegalStateException) {
                // Background starts may be restricted. Do not schedule retries.
            } catch (_: SecurityException) {
                // No longer allowed to run the foreground service.
            }
        }
        return START_NOT_STICKY
    }
}
