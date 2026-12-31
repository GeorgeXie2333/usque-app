package io.github.georgexie2333.usque

import android.system.ErrnoException
import android.system.OsConstants
import java.io.IOException
import java.util.IdentityHashMap

// OsConstants.ENONET needs API 31. Android's ARM/x86 NDK asm headers include
// asm-generic/errno.h, where this native errno is 64 on every supported ABI.
private const val ANDROID_ENONET = 64

internal object UnderlyingSocketBindingResult {
    // JNI contract with AndroidSocketProtector. Unknown results fail closed.
    const val BOUND = 0
    const val STALE = 1
    const val REJECTED = 2
    const val PROTECTION_FAILED = 3
    const val DUPLICATE_FAILED = 4
    const val BIND_FAILED = 5
    const val TRANSIENT_BIND = 6
    const val CLOSE_FAILED = 7
}

/** Protects and binds only the selected generation; rejected sockets never gain a fallback route. */
internal class UnderlyingSocketBinding<N : Any, D : Any>(
    private val destroyed: () -> Boolean,
    private val currentGeneration: () -> Long,
    private val networkForGeneration: (Long) -> N?,
    private val networkHandle: (N) -> Long,
    private val protect: (Int) -> Boolean,
    private val duplicate: (Int) -> D,
    private val bindToNetwork: (N, D) -> Unit,
    private val close: (D) -> Unit,
    private val classifyBind: (Exception) -> Int? = ::classifyNetworkBinding,
) {
    fun bind(
        descriptor: Int,
        expectedGeneration: Long,
        requireVpnProtection: Boolean,
    ): Int {
        if (descriptor < 0 || expectedGeneration < 0 || destroyed()) return UnderlyingSocketBindingResult.REJECTED
        if (currentGeneration() != expectedGeneration) return UnderlyingSocketBindingResult.STALE
        val network = networkForGeneration(expectedGeneration) ?: return UnderlyingSocketBindingResult.STALE
        if (requireVpnProtection) {
            val protected =
                try {
                    protect(descriptor)
                } catch (_: Exception) {
                    false
                }
            // Protection failures remain terminal even if the network changed at the same time.
            if (!protected) return UnderlyingSocketBindingResult.PROTECTION_FAILED
        }
        val protectedStatus = bindingStatus(expectedGeneration, network)
        if (protectedStatus != UnderlyingSocketBindingResult.BOUND) return protectedStatus
        val copy =
            try {
                duplicate(descriptor)
            } catch (_: Exception) {
                return UnderlyingSocketBindingResult.DUPLICATE_FAILED
            }
        var result: Int
        try {
            result = bindingStatus(expectedGeneration, network)
            if (result == UnderlyingSocketBindingResult.BOUND) {
                result =
                    try {
                        bindToNetwork(network, copy)
                        bindingStatus(expectedGeneration, network)
                    } catch (error: Exception) {
                        classifyBind(error)
                            ?: if (bindingStatus(expectedGeneration, network) == UnderlyingSocketBindingResult.STALE) {
                                UnderlyingSocketBindingResult.STALE
                            } else {
                                UnderlyingSocketBindingResult.BIND_FAILED
                            }
                    }
            }
        } finally {
            try {
                close(copy)
            } catch (_: Exception) {
                result = UnderlyingSocketBindingResult.CLOSE_FAILED
            }
        }
        if (destroyed()) return UnderlyingSocketBindingResult.REJECTED
        // A changed network supersedes successful or transient work, never a denial or cleanup failure.
        if (result == UnderlyingSocketBindingResult.BOUND || result == UnderlyingSocketBindingResult.TRANSIENT_BIND) {
            val status = bindingStatus(expectedGeneration, network)
            if (status != UnderlyingSocketBindingResult.BOUND) return status
        }
        return result
    }

    private fun bindingStatus(
        expectedGeneration: Long,
        network: N,
    ): Int =
        when {
            destroyed() -> {
                UnderlyingSocketBindingResult.REJECTED
            }

            currentGeneration() != expectedGeneration -> {
                UnderlyingSocketBindingResult.STALE
            }

            networkForGeneration(expectedGeneration)?.let(networkHandle) != networkHandle(network) -> {
                UnderlyingSocketBindingResult.STALE
            }

            else -> {
                UnderlyingSocketBindingResult.BOUND
            }
        }
}

/** Only Network.bindSocket I/O errors are eligible. Never parse the exception message. */
private fun classifyNetworkBinding(error: Exception): Int? =
    classifyNetworkBinding(
        error,
        setOf(OsConstants.ENETDOWN, OsConstants.ENETUNREACH, OsConstants.EHOSTUNREACH, OsConstants.EADDRNOTAVAIL),
    ) { cause -> (cause as? ErrnoException)?.errno }

/** Kept platform-free so errno matching and malformed cause chains can be tested on the host. */
internal fun classifyNetworkBinding(
    error: Throwable,
    transientErrors: Set<Int>,
    errnoOf: (Throwable) -> Int?,
): Int? {
    if (error !is IOException) return UnderlyingSocketBindingResult.BIND_FAILED
    val visited = IdentityHashMap<Throwable, Boolean>()
    var cause: Throwable? = error
    while (cause != null && visited.put(cause, true) == null) {
        if (cause is SecurityException) return UnderlyingSocketBindingResult.BIND_FAILED
        when (errnoOf(cause)) {
            null -> Unit
            ANDROID_ENONET -> return UnderlyingSocketBindingResult.STALE
            in transientErrors -> return UnderlyingSocketBindingResult.TRANSIENT_BIND
            else -> return UnderlyingSocketBindingResult.BIND_FAILED
        }
        cause = cause.cause
    }
    // An untyped I/O error alone cannot authorize a retry. A separately
    // observed network replacement still invalidates this descriptor.
    return null
}
