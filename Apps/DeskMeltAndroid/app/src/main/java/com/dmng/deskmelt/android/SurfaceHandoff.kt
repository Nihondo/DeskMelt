package com.dmng.deskmelt.android

/** Serial ownership of the stage's Surface. [sync] is called by one coroutine; [target] can change while release waits. */
internal class SurfaceHandoff<Owner : Any, Surface : Any>(
    private val target: () -> Pair<Owner?, Surface?>,
    private val release: suspend (Owner) -> Unit,
    private val attach: (Owner, Surface) -> Boolean,
) {
    private var owner: Owner? = null
    private var surface: Surface? = null

    suspend fun sync() {
        while (true) {
            val (wanted, nextSurface) = target()
            if (owner === wanted && surface === nextSurface) return
            val previous = owner
            owner = null
            surface = null
            if (previous != null) {
                release(previous)
                // Re-read both values after waiting: a different server or Surface may have been chosen.
                continue
            }
            if (wanted == null || nextSurface == null) return
            if (!attach(wanted, nextSurface)) return
            owner = wanted
            surface = nextSurface
        }
    }
}
