package dev.h6022.oscilloscope

import android.app.Activity
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.hardware.usb.UsbDevice
import android.hardware.usb.UsbDeviceConnection
import android.hardware.usb.UsbManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import androidx.appcompat.app.AppCompatActivity
import androidx.core.content.ContextCompat
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.Permission
import app.tauri.annotation.PermissionCallback
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin

private const val USB_PERMISSION = "dev.h6022.oscilloscope.USB_PERMISSION"

// Dal livello 37 la rete locale (LAN) è bloccata finché il permesso non è concesso. Si usa la stringa
// perché la costante manca nelle versioni precedenti dell'SDK.
private const val LOCAL_NETWORK = "android.permission.ACCESS_LOCAL_NETWORK"
private const val LOCAL_NETWORK_SDK = 37

// Oltre questo tempo una richiesta di permesso senza risposta fallisce.
private const val PERMISSION_TIMEOUT_MS = 60_000L

// Al ritorno in primo piano, attesa della risposta del dialogo prima di controllare il permesso.
private const val RESUME_CHECK_MS = 1_000L

@InvokeArg
class DeviceArgs {
  var vendorId: Int = 0
  var productId: Int = 0
}

@TauriPlugin(permissions = [Permission(strings = [LOCAL_NETWORK], alias = "localNetwork")])
class UsbPlugin(private val activity: Activity) : Plugin(activity) {
  private val usbManager = activity.getSystemService(Context.USB_SERVICE) as UsbManager

  // Connessioni aperte, per nome del dispositivo: il file descriptor passato a Rust resta valido finché sono aperte.
  private val connections = mutableMapOf<String, UsbDeviceConnection>()

  private val handler = Handler(Looper.getMainLooper())

  // Richiesta di permesso in corso. Il dialogo di sistema può sparire senza risposta (tasto Home):
  // al ritorno nell'app, o allo scadere del tempo, la richiesta si chiude comunque.
  private var pending: PendingPermission? = null

  private inner class PendingPermission(val invoke: Invoke, val device: UsbDevice) : BroadcastReceiver() {
    private var done = false
    private val timeout = Runnable { finish("USB permission request timed out") }

    fun start(request: PendingIntent) {
      ContextCompat.registerReceiver(
        activity,
        this,
        IntentFilter(USB_PERMISSION),
        ContextCompat.RECEIVER_NOT_EXPORTED
      )
      handler.postDelayed(timeout, PERMISSION_TIMEOUT_MS)
      usbManager.requestPermission(device, request)
    }

    override fun onReceive(context: Context, intent: Intent) {
      val granted = intent.getBooleanExtra(UsbManager.EXTRA_PERMISSION_GRANTED, false)
      finish(if (granted) null else "USB permission denied")
    }

    /** Chiude la richiesta: collega se il permesso c'è, altrimenti rifiuta con `error`. */
    fun finish(error: String?) {
      if (done) return
      done = true
      handler.removeCallbacks(timeout)
      activity.unregisterReceiver(this)
      if (pending === this) pending = null
      if (usbManager.hasPermission(device)) connect(invoke, device) else invoke.reject(error ?: "USB permission denied")
    }
  }

  override fun onResume(activity: AppCompatActivity) {
    val request = pending ?: return
    handler.postDelayed({ request.finish("USB permission not granted") }, RESUME_CHECK_MS)
  }

  private fun localNetworkGranted(): Boolean =
    Build.VERSION.SDK_INT < LOCAL_NETWORK_SDK ||
      activity.checkSelfPermission(LOCAL_NETWORK) == PackageManager.PERMISSION_GRANTED

  /** Chiede il permesso di rete locale se manca; risolve `{ granted }` anche quando l'utente rifiuta. */
  @Command
  fun localNetwork(invoke: Invoke) {
    if (localNetworkGranted()) {
      invoke.resolve(JSObject().put("granted", true))
      return
    }
    handler.post { requestPermissionForAlias("localNetwork", invoke, "localNetworkResult") }
  }

  @PermissionCallback
  fun localNetworkResult(invoke: Invoke) {
    invoke.resolve(JSObject().put("granted", localNetworkGranted()))
  }

  @Command
  fun list(invoke: Invoke) {
    val args = invoke.parseArgs(DeviceArgs::class.java)
    val devices = usbManager.deviceList.values
    prune(devices.map { it.deviceName }.toSet())
    val found = devices
      .filter { it.vendorId == args.vendorId && it.productId == args.productId }
      .map { JSObject().put("vendorId", it.vendorId).put("productId", it.productId) }
    invoke.resolve(JSObject().put("devices", JSArray(found)))
  }

  @Command
  fun open(invoke: Invoke) {
    val args = invoke.parseArgs(DeviceArgs::class.java)
    val devices = usbManager.deviceList.values
    prune(devices.map { it.deviceName }.toSet())
    val device = devices.firstOrNull { it.vendorId == args.vendorId && it.productId == args.productId }
    if (device == null) {
      invoke.reject(String.format("no USB device %04x:%04x", args.vendorId, args.productId))
      return
    }
    if (usbManager.hasPermission(device)) {
      connect(invoke, device)
      return
    }
    // Una sola richiesta alla volta: quella vecchia si chiude.
    pending?.finish("USB permission request replaced")
    // Il sistema compila il PendingIntent con l'esito: serve FLAG_MUTABLE e il pacchetto esplicito.
    val intent = Intent(USB_PERMISSION).setPackage(activity.packageName)
    val request = PendingIntent.getBroadcast(activity, 0, intent, PendingIntent.FLAG_MUTABLE)
    val permission = PendingPermission(invoke, device)
    pending = permission
    permission.start(request)
  }

  private fun connect(invoke: Invoke, device: UsbDevice) {
    val connection = usbManager.openDevice(device)
    if (connection == null) {
      invoke.reject("cannot open the USB device")
      return
    }
    connections.remove(device.deviceName)?.close()
    connections[device.deviceName] = connection
    invoke.resolve(JSObject().put("fd", connection.fileDescriptor))
  }

  // Chiude le connessioni dei dispositivi non più presenti.
  private fun prune(present: Set<String>) {
    val gone = connections.keys.filter { it !in present }
    for (name in gone) {
      connections.remove(name)?.close()
    }
  }
}
