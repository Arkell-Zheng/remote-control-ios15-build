package com.rc.android.state

import java.nio.file.Files
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class EasyTierPluginInstallerTest {
    @get:Rule val tmp = TemporaryFolder()
    private val digest = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"

    @Test fun missingPluginAndUntrustedBytesAreNeverPublished() {
        val files = tmp.root
        assertFalse(EasyTierPluginInstaller.installed(files))
        for ((bytes, size) in listOf("bad" to 3L, "abcd" to 3L, "ab" to 3L)) {
            assertThrows(IllegalArgumentException::class.java) {
                EasyTierPluginInstaller.publish(files, bytes.byteInputStream(), digest, size)
            }
            assertFalse(EasyTierPluginInstaller.installed(files))
            assertTrue(EasyTierPluginInstaller.library(files).parentFile!!.list()!!.isEmpty())
        }
    }

    @Test fun verifiedBytesArePublishedAndBadReplacementPreservesThem() {
        val files = tmp.root
        EasyTierPluginInstaller.publish(files, "abc".byteInputStream(), digest, 3)
        val lib = EasyTierPluginInstaller.library(files)
        try {
            assertThrows(IllegalArgumentException::class.java) {
                EasyTierPluginInstaller.publish(files, "bad".byteInputStream(), digest, 3)
            }
            assertArrayEquals("abc".toByteArray(), Files.readAllBytes(lib.toPath()))
        } finally {
            // Windows test host denies unlink of readonly files; Android uses directory permissions.
            assertTrue(lib.setWritable(true))
        }
        EasyTierPluginInstaller.uninstall(files)
        assertFalse(EasyTierPluginInstaller.installed(files))
    }

    @Test fun candidateUrlsPreferMirrorListAndDeduplicateFallback() {
        assertEquals(
            listOf("https://cnb.cool/a/b", "https://github.com/a/b"),
            EasyTierPluginInstaller.candidateUrls(
                listOf("https://cnb.cool/a/b", "https://github.com/a/b"),
                "https://github.com/a/b",
            ),
        )
    }

    @Test fun peerValidationSupportsSixSchemesAndRejectsMalformed() {
        for (ok in listOf(
            "tcp://node.example:11010",
            "udp://node.example:11010",
            "ws://node.example:11011",
            "ws://node.example:80/ws",
            "wss://node.example:443/easytier/ws",
            "wg://node.example:11011",
            "quic://node.example:11012",
            "tcp://[::1]:11010",
            "wss://[2001:db8::1]:443/ws",
        )) {
            assertTrue("expected valid: $ok", isValidEasyTierPeerUrl(ok))
        }
        for (bad in listOf(
            "",
            "node.example:11010",
            "http://node.example:80",
            "TCP://node.example:11010",
            "tcp://node.example:0",
            "tcp://node.example:65536",
            "tcp://node.example:+11010",
            "tcp://node.example",
            "tcp://:11010",
            "tcp://node.example:11010/path",
            "udp://node.example:11010/path",
            "wg://node.example:11011/path",
            "quic://node.example:11012/path",
            "ws://node.example:11011/ws?token=1",
            "wss://node.example:11012/ws#frag",
            "ws://user@node.example:11011/ws",
            "tcp://node.example:11010 extra",
            "tcp://[::1]",
            "tcp://[]:11010",
        )) {
            assertFalse("expected invalid: $bad", isValidEasyTierPeerUrl(bad))
        }
    }

    @Test fun parseCustomPeersSplitsNormalizesDeduplicatesAndFindsFirstInvalid() {
        val parsed = parseCustomEasyTierPeers(
            "  TCP://a.example:11010, udp://b.example:11010，ws://c.example:11011/ws;wss://d.example:443/et；wg://e.example:11011\nquic://f.example:11012\ttcp://a.example:11010  ",
        )
        assertEquals(
            listOf(
                "tcp://a.example:11010",
                "udp://b.example:11010",
                "ws://c.example:11011/ws",
                "wss://d.example:443/et",
                "wg://e.example:11011",
                "quic://f.example:11012",
            ),
            parsed,
        )
        assertNull(firstInvalidEasyTierPeer(parsed))
        val mixed = parseCustomEasyTierPeers("tcp://ok:11010, bad://nope:11010, quic://ok2:11012")
        assertEquals("bad://nope:11010", firstInvalidEasyTierPeer(mixed))
    }
}
