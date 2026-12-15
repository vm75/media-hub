package top.aalay.mediahub

import org.junit.Assert.*
import org.junit.Test
import java.io.ByteArrayOutputStream

class TvUpdatesTest {
    private val hash = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    private val v7Hash = "1111111111111111111111111111111111111111111111111111111111111111"
    private val v8Hash = "2222222222222222222222222222222222222222222222222222222222222222"
    private val metadata = """{"tag_name":"v0.10.0","draft":false,"prerelease":false,"assets":[
        {"name":"media-hub-v0.10.0.apk.sha256"},
        {"name":"media-hub-v0.10.0.apk","size":3,"digest":"sha256:$hash","browser_download_url":"https://example.invalid"}
    ]}"""
    private val splitMetadata = """{"tag_name":"v0.10.0","draft":false,"prerelease":false,"assets":[
        {"name":"media-hub-v0.10.0-armeabi-v7a.apk.sha256"},
        {"name":"media-hub-v0.10.0-armeabi-v7a.apk","size":7,"digest":"sha256:$v7Hash","browser_download_url":"https://example.invalid"},
        {"name":"media-hub-v0.10.0-arm64-v8a.apk.sha256"},
        {"name":"media-hub-v0.10.0-arm64-v8a.apk","size":9,"digest":"sha256:$v8Hash","browser_download_url":"https://example.invalid"}
    ]}"""

    @Test fun stableUpgradeUsesNumericOrderAndFixedOrigin() {
        val release = parseRelease(metadata, "0.9.9", listOf("arm64-v8a", "armeabi-v7a"))!!
        assertEquals("https://github.com/vm75/media-hub/releases/download/v0.10.0/media-hub-v0.10.0.apk", release.url)
        assertNull(parseRelease(metadata, "0.10.0", listOf("arm64-v8a")))
        assertNull(parseRelease(metadata, "1.0.0", listOf("arm64-v8a")))
    }

    @Test fun selectsPreferredCompatibleAbiAsset() {
        val v7 = parseRelease(splitMetadata, "0.1.4", listOf("armeabi-v7a", "armeabi"))!!
        assertEquals("https://github.com/vm75/media-hub/releases/download/v0.10.0/media-hub-v0.10.0-armeabi-v7a.apk", v7.url)
        assertEquals(7L, v7.size)
        assertEquals(v7Hash, v7.sha256)

        val v8 = parseRelease(splitMetadata, "0.1.4", listOf("arm64-v8a", "armeabi-v7a", "armeabi"))!!
        assertEquals("https://github.com/vm75/media-hub/releases/download/v0.10.0/media-hub-v0.10.0-arm64-v8a.apk", v8.url)
        assertEquals(9L, v8.size)
        assertEquals(v8Hash, v8.sha256)

        val fallback = parseRelease(splitMetadata, "0.1.4", listOf("x86_64", "armeabi-v7a"))!!
        assertEquals("https://github.com/vm75/media-hub/releases/download/v0.10.0/media-hub-v0.10.0-armeabi-v7a.apk", fallback.url)
    }

    @Test fun rejectsSplitReleaseWithoutCompatibleAbiOrDuplicateAsset() {
        assertThrows(IllegalArgumentException::class.java) {
            parseRelease(splitMetadata, "0.1.4", listOf("x86_64", "x86"))
        }
        assertThrows(IllegalArgumentException::class.java) {
            parseRelease(splitMetadata, "0.1.4", listOf("../arm64-v8a"))
        }
        val duplicate = splitMetadata.replace("media-hub-v0.10.0-arm64-v8a.apk\"", "media-hub-v0.10.0-armeabi-v7a.apk\"")
        assertThrows(IllegalArgumentException::class.java) {
            parseRelease(duplicate, "0.1.4", listOf("armeabi-v7a"))
        }
    }

    @Test fun rejectUnexpectedReleases() {
        for (invalid in listOf(metadata.replace("false","true"), metadata.replace("v0.10.0","v0.10.0-rc1"),
            metadata.replace(".apk",".zip"), metadata.replace(hash,"bad"))) {
            assertThrows(IllegalArgumentException::class.java) {
                parseRelease(invalid, "0.1.1", listOf("arm64-v8a", "armeabi-v7a"))
            }
        }
    }

    @Test fun enforceSizeAndDigest() {
        val release = parseRelease(metadata, "0.1.1", listOf("arm64-v8a"))!!
        val output = ByteArrayOutputStream()
        verifyDownload(release, "abc".byteInputStream(), output)
        assertEquals("abc", output.toString())
        for (bad in listOf("ab","abd","abcd")) {
            assertThrows(IllegalArgumentException::class.java) {
                verifyDownload(release, bad.byteInputStream(), ByteArrayOutputStream())
            }
        }
    }
}
