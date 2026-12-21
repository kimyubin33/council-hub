package org.council.workroom

import android.Manifest
import android.app.Activity
import android.app.KeyguardManager
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.os.Build
import androidx.activity.result.ActivityResult
import androidx.biometric.BiometricManager.Authenticators
import androidx.biometric.BiometricPrompt
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat
import androidx.fragment.app.FragmentActivity
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.Permission
import app.tauri.annotation.PermissionCallback
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import com.google.firebase.FirebaseApp
import com.google.firebase.messaging.FirebaseMessaging
import com.google.firebase.messaging.FirebaseMessagingService
import com.google.firebase.messaging.RemoteMessage

private const val CHANNEL = "council"
private const val NOTIFICATION = 64
private const val BINDING = "binding"
private fun Context.registration() = getSharedPreferences("push", Context.MODE_PRIVATE)
private fun Context.notifications(): NotificationManager {
    val manager = getSystemService(NotificationManager::class.java)
    manager.createNotificationChannel(NotificationChannel(
        CHANNEL, "학생회 알림", NotificationManager.IMPORTANCE_DEFAULT
    ))
    return manager
}

private fun Invoke.reply(status: String, token: String? = null) {
    val result = JSObject()
    result.put("status", status)
    if (token != null) result.put("token", token)
    resolve(result)
}

@TauriPlugin(permissions = [
    Permission(strings = [Manifest.permission.POST_NOTIFICATIONS], alias = "notifications")
])
class DevicePlugin(private val host: Activity) : Plugin(host) {
    private var pending: Invoke? = null

    private fun finish(invoke: Invoke, status: String) {
        if (pending !== invoke) return
        pending = null
        invoke.reply(status)
    }

    // Only a fresh OS callback can complete the command for this approval.
    @Command
    fun approve(invoke: Invoke) {
        host.runOnUiThread {
            val screen = host as? FragmentActivity
            if (screen == null || screen.isFinishing || screen.isDestroyed || pending != null ||
                !screen.getSystemService(KeyguardManager::class.java).isDeviceSecure) {
                invoke.reply("unavailable")
                return@runOnUiThread
            }
            pending = invoke
            val test = invoke.getArgs().optBoolean("test", false)
            val title = if (test) "기기 인증 연습" else "학생회 결재 승인"
            try {
                if (Build.VERSION.SDK_INT < 30) {
                    @Suppress("DEPRECATION")
                    val lock = screen.getSystemService(KeyguardManager::class.java)
                        .createConfirmDeviceCredentialIntent(title, "기기 잠금을 확인해 주세요.")
                    if (lock == null) finish(invoke, "unavailable")
                    else startActivityForResult(invoke, lock, "credential")
                    return@runOnUiThread
                }
                val prompt = BiometricPrompt(screen, ContextCompat.getMainExecutor(screen),
                    object : BiometricPrompt.AuthenticationCallback() {
                        override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) {
                            finish(invoke, "verified")
                        }
                        override fun onAuthenticationError(code: Int, message: CharSequence) {
                            finish(invoke, "cancelled")
                        }
                    })
                prompt.authenticate(BiometricPrompt.PromptInfo.Builder()
                    .setTitle(title)
                    .setSubtitle(if (test) "실제 결재 요청은 보내지 않습니다." else "검토한 서류를 승인하려면 본인을 확인하세요.")
                    .setAllowedAuthenticators(Authenticators.BIOMETRIC_STRONG or Authenticators.DEVICE_CREDENTIAL)
                    .build())
            } catch (_: Exception) { finish(invoke, "unavailable") }
        }
    }

    @ActivityCallback
    fun credential(invoke: Invoke, result: ActivityResult) {
        finish(invoke, if (result.resultCode == Activity.RESULT_OK) "verified" else "cancelled")
    }

    @Command
    fun registration(invoke: Invoke) {
        if (FirebaseApp.getApps(host).isEmpty()) {
            invoke.reply("unconfigured")
            return
        }
        if (Build.VERSION.SDK_INT >= 33 && invoke.getArgs().optBoolean("ask") &&
            !host.notifications().areNotificationsEnabled()) {
            host.runOnUiThread { requestPermissionForAlias("notifications", invoke, "permission") }
        } else permission(invoke)
    }

    @PermissionCallback
    fun permission(invoke: Invoke) {
        val manager = host.notifications()
        if (!manager.areNotificationsEnabled() ||
            manager.getNotificationChannel(CHANNEL).importance == NotificationManager.IMPORTANCE_NONE) {
            invoke.reply("denied")
            return
        }
        FirebaseMessaging.getInstance().token.addOnCompleteListener { task ->
            if (task.isSuccessful) invoke.reply("ready", task.result)
            else invoke.reply("unavailable")
        }
    }

    @Command
    fun bind(invoke: Invoke) {
        val binding = invoke.getArgs().optString(BINDING, "")
        synchronized(CouncilMessaging::class.java) {
            host.registration().edit().putString(BINDING, binding).apply()
            if (binding.isEmpty()) host.getSystemService(NotificationManager::class.java).cancel(NOTIFICATION)
        }
        invoke.reply("ok")
    }
}

// Data-only delivery prevents Android displaying a stale notification after
// logout. No title, sender, document identifier, account or action is accepted.
class CouncilMessaging : FirebaseMessagingService() {
    override fun onMessageReceived(message: RemoteMessage) {
        val binding = message.data[BINDING] ?: return
        synchronized(CouncilMessaging::class.java) {
            if (binding.isBlank() || registration().getString(BINDING, null) != binding) return
            val manager = notifications()
            if (!manager.areNotificationsEnabled()) return
            val open = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java)
                .addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP),
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
            val notification = NotificationCompat.Builder(this, CHANNEL)
                .setSmallIcon(android.R.drawable.ic_dialog_info)
                .setContentTitle("학생회 업무실")
                .setContentText("새 알림이 있습니다. 앱에서 확인하세요.")
                .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
                .setAutoCancel(true).setContentIntent(open).build()
            try { manager.notify(NOTIFICATION, notification) } catch (_: SecurityException) { }
        }
    }
}
