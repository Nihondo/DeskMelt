package com.dmng.deskmelt.android

import java.io.File
import javax.xml.parsers.DocumentBuilderFactory
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The English and the Japanese strings have the same names and the same placeholders (`%1$s`, `%2$d`…), so that a screen
 * never shows a missing string or a wrong argument in one language (the Apple clients' `DMLocalizationTests`, in short).
 */
class StringsParityTest {
    private fun read(path: String): Map<String, String> {
        val file = File(path)
        assertTrue("${file.absolutePath} is missing", file.exists())
        val document = DocumentBuilderFactory.newInstance().newDocumentBuilder().parse(file)
        val nodes = document.getElementsByTagName("string")
        return (0 until nodes.length).associate { nodes.item(it).attributes.getNamedItem("name").nodeValue to nodes.item(it).textContent }
    }

    private val english get() = read("src/main/res/values/strings.xml")
    private val japanese get() = read("src/main/res/values-ja/strings.xml")

    @Test
    fun bothLanguagesHaveTheSameStrings() {
        assertEquals("only in English", emptySet<String>(), english.keys - japanese.keys)
        assertEquals("only in Japanese", emptySet<String>(), japanese.keys - english.keys)
    }

    @Test
    fun bothLanguagesTakeTheSameArguments() {
        val placeholder = Regex("%(\\d+\\$)?[sd]")
        val japanese = japanese
        for ((name, text) in english) {
            val expected = placeholder.findAll(text).map { it.value }.sorted().toList()
            val actual = placeholder.findAll(japanese[name] ?: "").map { it.value }.sorted().toList()
            assertEquals("the placeholders of $name", expected, actual)
        }
    }

    @Test
    fun noStringIsEmpty() {
        for ((name, text) in english) assertTrue("$name is empty in English", text.isNotBlank())
        for ((name, text) in japanese) assertTrue("$name is empty in Japanese", text.isNotBlank())
    }
}
