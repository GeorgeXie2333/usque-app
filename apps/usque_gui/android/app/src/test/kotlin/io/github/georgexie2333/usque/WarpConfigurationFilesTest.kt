package io.github.georgexie2333.usque

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayInputStream
import java.io.IOException
import java.io.InputStream

class WarpConfigurationFilesTest {
    @Test
    fun readsShortChunksUntilEofClosesTheStreamAndClearsOnRequest() {
        var closed = false
        val input =
            object : ByteArrayInputStream("{\"id\":\"x\"}\n".toByteArray()) {
                override fun read(
                    buffer: ByteArray,
                    offset: Int,
                    length: Int,
                ): Int = super.read(buffer, offset, minOf(length, 3))

                override fun close() {
                    closed = true
                    super.close()
                }
            }
        val result = WarpConfigurationFiles.read("config.json") { input }
        assertEquals("config.json", result["name"])
        assertFalse(result.containsKey("error"))
        val bytes = result["bytes"] as ByteArray
        assertArrayEquals("{\"id\":\"x\"}\n".toByteArray(), bytes)
        assertTrue(closed)
        WarpConfigurationFiles.clear(result)
        assertTrue(bytes.all { it == 0.toByte() })
    }

    @Test
    fun acceptsTheExactBoundaryAndRejectsOversizedEmptyAndUnavailableFiles() {
        val limit = WarpConfigurationFiles.MAX_BYTES
        assertEquals(32 * 1024, limit)
        assertEquals(
            limit,
            (
                WarpConfigurationFiles.read("boundary") {
                    ByteArrayInputStream(ByteArray(limit) { 1 })
                }["bytes"] as ByteArray
            ).size,
        )
        assertEquals(
            "IMPORT_CONFIG_TOO_LARGE",
            WarpConfigurationFiles.read("large") { ByteArrayInputStream(ByteArray(limit + 1)) }["error"],
        )
        assertEquals(
            "IMPORT_FILE_READ_FAILED",
            WarpConfigurationFiles.read("empty") { ByteArrayInputStream(byteArrayOf()) }["error"],
        )
        assertEquals("IMPORT_FILE_READ_FAILED", WarpConfigurationFiles.read("missing") { null }["error"])
    }

    @Test
    fun anOversizedReplyNeverCarriesBytes() {
        val result =
            WarpConfigurationFiles.read("large.json") {
                ByteArrayInputStream(ByteArray(WarpConfigurationFiles.MAX_BYTES + 10) { 7 })
            }
        assertEquals(mapOf("name" to "large.json", "error" to "IMPORT_CONFIG_TOO_LARGE"), result)
    }

    @Test
    fun exceptionDetailsNeverReachTheReply() {
        val result = WarpConfigurationFiles.read("bad.json") { throw IOException("private path and secret") }
        assertEquals(mapOf("name" to "bad.json", "error" to "IMPORT_FILE_READ_FAILED"), result)
        assertFalse(result.toString().contains("private"))
    }

    @Test
    fun zeroProgressCannotHangTheReader() {
        val result =
            WarpConfigurationFiles.read("stalled") {
                object : InputStream() {
                    override fun read(): Int = 0

                    override fun read(
                        buffer: ByteArray,
                        offset: Int,
                        length: Int,
                    ): Int = 0
                }
            }
        assertEquals("IMPORT_FILE_READ_FAILED", result["error"])
    }

    @Test
    fun clearIgnoresRepliesWithoutBytes() {
        WarpConfigurationFiles.clear(mapOf("name" to "x", "error" to "IMPORT_FILE_READ_FAILED"))
    }
}
