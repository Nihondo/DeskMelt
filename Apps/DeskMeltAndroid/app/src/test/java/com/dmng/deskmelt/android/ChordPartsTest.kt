package com.dmng.deskmelt.android

import org.junit.Assert.assertEquals
import org.junit.Test

/** The key mapping screen draws a rule's chord as key caps: the modifiers in front of the name, then the key. */
class ChordPartsTest {
    @Test
    fun modifiersComeFirstAndTheRestIsTheKey() {
        assertEquals(listOf("⌃", "⌥") to "C", chordParts("⌃⌥C"))
        assertEquals(emptyList<String>() to "かな", chordParts("かな"))
        assertEquals(listOf("⌘", "⇧") to "Page Up", chordParts("⌘⇧Page Up"))
    }

    @Test
    fun aKeyNamedWithASymbolKeepsItsName() {
        // The arrows and the yen sign are keys, not modifiers.
        assertEquals(listOf("⌃") to "←", chordParts("⌃←"))
        assertEquals(emptyList<String>() to "¥", chordParts("¥"))
    }
}
