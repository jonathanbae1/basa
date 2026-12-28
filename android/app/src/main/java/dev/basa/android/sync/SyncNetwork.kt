package dev.basa.android.sync

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities

enum class Access { OFFLINE, METERED, UNMETERED }

class SyncNetwork(context: Context) {
    private val appContext = context.applicationContext
    private val connectivity =
        appContext.getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager

    private data class Current(val access: Access, val validated: Boolean)

    private fun query(): Current {
        val network = connectivity.activeNetwork ?: return Current(Access.OFFLINE, false)
        val caps = connectivity.getNetworkCapabilities(network) ?: return Current(Access.OFFLINE, false)
        if (!caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)) {
            return Current(Access.OFFLINE, false)
        }
        if (caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_CAPTIVE_PORTAL)) {
            return Current(Access.OFFLINE, false)
        }
        if (!caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_RESTRICTED)) {
            return Current(Access.OFFLINE, false)
        }
        val access = if (caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED)) {
            Access.UNMETERED
        } else {
            Access.METERED
        }
        val validated = caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED)
        return Current(access, validated)
    }

    fun current(): Access = query().access

    fun validated(): Boolean = query().validated

    fun observe(onChange: (Access) -> Unit): AutoCloseable {
        val lock = Any()
        var last: Current? = null
        var closed = false
        val callback = object : ConnectivityManager.NetworkCallback() {
            private fun notifyCurrent() {
                val value = query()
                val changed = synchronized(lock) {
                    if (closed) return
                    val previous = last
                    last = value
                    previous != value
                }
                if (changed) onChange(value.access)
            }

            override fun onAvailable(network: Network) = notifyCurrent()
            override fun onCapabilitiesChanged(network: Network, networkCapabilities: NetworkCapabilities) =
                notifyCurrent()
            override fun onLost(network: Network) = notifyCurrent()
            override fun onUnavailable() = notifyCurrent()
        }
        val initial = query()
        synchronized(lock) { last = initial }
        connectivity.registerDefaultNetworkCallback(callback)
        onChange(initial.access)
        return AutoCloseable {
            synchronized(lock) {
                if (closed) return@AutoCloseable
                closed = true
            }
            try {
                connectivity.unregisterNetworkCallback(callback)
            } catch (_: IllegalArgumentException) {
                // Already gone.
            }
        }
    }
}
