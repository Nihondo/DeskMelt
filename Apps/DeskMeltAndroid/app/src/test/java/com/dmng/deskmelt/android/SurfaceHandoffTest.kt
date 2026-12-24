package com.dmng.deskmelt.android

import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Test

class SurfaceHandoffTest {
    @Test
    fun aSwitchWaitsForReleaseAndUsesTheLatestTarget() = runBlocking {
        val a = Any()
        val b = Any()
        val c = Any()
        val surface = Any()
        var target: Pair<Any?, Any?> = a to surface
        val releasing = CompletableDeferred<Unit>()
        val released = CompletableDeferred<Unit>()
        val attached = mutableListOf<Any>()
        val handoff = SurfaceHandoff(
            target = { target },
            release = { releasing.complete(Unit); released.await() },
            attach = { owner, _ -> attached.add(owner); true },
        )
        handoff.sync()
        target = b to surface
        val switch = launch { handoff.sync() }
        releasing.await()
        assertEquals(listOf(a), attached)
        target = c to surface
        released.complete(Unit)
        switch.join()
        assertEquals(listOf(a, c), attached)
    }

    @Test
    fun aReplacementSurfaceReleasesTheOldOneEvenForTheSameSession() = runBlocking {
        val owner = Any()
        val first = Any()
        val second = Any()
        var target: Pair<Any?, Any?> = owner to first
        val events = mutableListOf<Any>()
        val release = Any()
        val handoff = SurfaceHandoff(
            target = { target },
            release = { events.add(release) },
            attach = { _, surface -> events.add(surface); true },
        )
        handoff.sync()
        handoff.sync()
        target = owner to second
        handoff.sync()
        target = null to null
        handoff.sync()
        assertEquals(listOf(first, release, second, release), events)
    }

    @Test
    fun aSurfaceDestroyedDuringReleaseIsNeverAttached() = runBlocking {
        val a = Any()
        val b = Any()
        val surface = Any()
        var target: Pair<Any?, Any?> = a to surface
        val attached = mutableListOf<Any>()
        val handoff = SurfaceHandoff(
            target = { target },
            release = { target = null to null },
            attach = { owner, _ -> attached.add(owner); true },
        )
        handoff.sync()
        target = b to surface
        handoff.sync()
        assertEquals(listOf(a), attached)
    }
}
