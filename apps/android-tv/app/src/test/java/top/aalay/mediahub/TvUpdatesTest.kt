package top.aalay.mediahub

import org.junit.Assert.*
import org.junit.Test
import java.io.ByteArrayOutputStream

class TvUpdatesTest {
    private val hash = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    private val metadata = """{"tag_name":"v0.10.0","draft":false,"prerelease":false,"assets":[
        {"name":"media-hub-v0.10.0.apk.sha256"},
        {"name":"media-hub-v0.10.0.apk","size":3,"digest":"sha256:$hash","browser_download_url":"https://example.invalid"}
    ]}"""

    @Test fun stableUpgradeUsesNumericOrderAndFixedOrigin() {
        val release = parseRelease(metadata, "0.9.9")!!
        assertEquals("https://github.com/vm75/media-hub/releases/download/v0.10.0/media-hub-v0.10.0.apk", release.url)
        assertNull(parseRelease(metadata, "0.10.0"))
        assertNull(parseRelease(metadata, "1.0.0"))
    }

    @Test fun rejectUnexpectedReleases() {
        for (invalid in listOf(metadata.replace("false","true"), metadata.replace("v0.10.0","v0.10.0-rc1"),
            metadata.replace(".apk",".zip"), metadata.replace(hash,"bad"))) {
            assertThrows(IllegalArgumentException::class.java) { parseRelease(invalid, "0.1.1") }
        }
    }

    @Test fun enforceSizeAndDigest() {
        val release = parseRelease(metadata, "0.1.1")!!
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
