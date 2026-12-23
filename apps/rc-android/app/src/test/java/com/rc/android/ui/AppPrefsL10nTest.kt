package com.rc.android.ui

import com.rc.android.model.AppLanguage
import com.rc.android.model.MonitorInfo
import com.rc.android.model.ThemeMode
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class AppPrefsL10nTest {
    @Test
    fun themeModeRoundTripsPrefs() {
        assertEquals(ThemeMode.System, ThemeMode.fromPref(null))
        assertEquals(ThemeMode.System, ThemeMode.fromPref("unknown"))
        assertEquals(ThemeMode.Light, ThemeMode.fromPref(ThemeMode.Light.prefValue))
        assertEquals(ThemeMode.Dark, ThemeMode.fromPref(ThemeMode.Dark.prefValue))
    }

    @Test
    fun appLanguageRoundTripsPrefsAndResolves() {
        assertEquals(AppLanguage.System, AppLanguage.fromPref(null))
        assertEquals(AppLanguage.Zh, AppLanguage.fromPref(AppLanguage.Zh.prefValue))
        assertEquals(AppLanguage.En, AppLanguage.fromPref(AppLanguage.En.prefValue))

        assertFalse(resolveRcStrings(AppLanguage.Zh).isEn)
        assertTrue(resolveRcStrings(AppLanguage.En).isEn)
    }

    private fun mon(
        index: Int,
        primary: Boolean = false,
        isVirtual: Boolean = false,
        slot: Int = 0,
    ) = MonitorInfo(
        index = index,
        name = "m$index",
        x = 0,
        y = 0,
        width = 1920,
        height = 1080,
        primary = primary,
        rotation = 0,
        isVirtual = isVirtual,
        slot = slot,
    )

    @Test
    fun localizedFormatHelpersProduceExpectedCopy() {
        val mixed = listOf(
            mon(0, primary = true),
            mon(1, primary = false),
            mon(2, isVirtual = true, slot = 1),
        )
        assertEquals("主屏 1", ZhRcStrings.monitorTitle(mixed, 0))
        assertEquals("屏幕 2", ZhRcStrings.monitorTitle(mixed, 1))
        assertEquals("虚拟屏 1", ZhRcStrings.monitorTitle(mixed, 2))
        assertEquals("Main 1", EnRcStrings.monitorTitle(mixed, 0))
        assertEquals("Display 2", EnRcStrings.monitorTitle(mixed, 1))
        assertEquals("Virtual 1", EnRcStrings.monitorTitle(mixed, 2))

        assertEquals("2 台", ZhRcStrings.countDevices(2))
        assertEquals("2", EnRcStrings.countDevices(2))
    }

    @Test
    fun glassTranslucencyScalesAlphaAndPreservesBaseline() {
        val base = 0.72f
        assertEquals(base, scaleGlassOverlayAlpha(base, 50), 0.0001f)
        val opaque = scaleGlassOverlayAlpha(base, 0)
        val clear = scaleGlassOverlayAlpha(base, 100)
        assertTrue(opaque > base && opaque <= 0.96f)
        assertTrue(clear < base && clear >= base * 0.48f - 0.001f)
        assertEquals(opaque, scaleGlassOverlayAlpha(base, -25), 0.0001f)
        assertEquals(clear, scaleGlassOverlayAlpha(base, 150), 0.0001f)

        assertEquals("背景通透度", ZhRcStrings.glassTranslucencyTitle)
        assertEquals("Background Translucency", EnRcStrings.glassTranslucencyTitle)
    }

    @Test
    fun virtualDisplayNumberingIsSequentialRegardlessOfSlot() {
        val afterDelete = listOf(
            mon(0, isVirtual = true, slot = 2),
            mon(1, isVirtual = true, slot = 3),
        )
        assertEquals("虚拟屏 1", ZhRcStrings.monitorTitle(afterDelete, 0))
        assertEquals("虚拟屏 2", ZhRcStrings.monitorTitle(afterDelete, 1))
        assertEquals("Virtual 1", EnRcStrings.monitorTitle(afterDelete, 0))
        assertEquals("Virtual 2", EnRcStrings.monitorTitle(afterDelete, 1))

        val privacyAuto = listOf(
            mon(0, primary = true),
            mon(1, isVirtual = true, slot = 0),
        )
        assertEquals("主屏 1", ZhRcStrings.monitorTitle(privacyAuto, 0))
        assertEquals("虚拟屏 1", ZhRcStrings.monitorTitle(privacyAuto, 1))
        assertEquals("Virtual 1", EnRcStrings.monitorTitle(privacyAuto, 1))

        val singleVirtual = listOf(mon(0, isVirtual = true, slot = 3))
        assertEquals("虚拟屏 1", ZhRcStrings.monitorTitle(singleVirtual, 0))
    }
}
