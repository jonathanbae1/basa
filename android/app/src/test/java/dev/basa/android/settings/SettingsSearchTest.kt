package dev.basa.android.settings

import java.text.Normalizer
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SettingsSearchTest {
    @Test
    fun blankQueryMatchesEverything() {
        assertTrue(matchesSetting("", listOf("Sync")))
        assertTrue(matchesSetting("  \t ", listOf("Editor")))
    }

    @Test
    fun koreanControlAliasesMatch() {
        val sync = listOf("동기화", "허브 연결", "기기 토큰", "지금 동기화")
        assertTrue(matchesSetting("토큰", sync))
        assertTrue(matchesSetting("허브 토큰", sync))
        assertTrue(matchesSetting("동기화", sync))
        val editor = listOf("편집기", "입력할 때 맞춤법 검사", "페이지를 읽기 전용으로 열기")
        assertTrue(matchesSetting("맞춤법", editor))
        assertTrue(matchesSetting("읽기 전용", editor))
        assertTrue(matchesSetting(Normalizer.normalize("토큰", Normalizer.Form.NFD), sync))
    }

    @Test
    fun accentedNamesMatchWithoutAccents() {
        val themes = listOf("Café Crème", "Seoul Blossom")
        assertTrue(matchesSetting("cafe", themes))
        assertTrue(matchesSetting("CREME", themes))
        assertTrue(matchesSetting("café", themes))
        assertTrue(matchesSetting("blossom", themes))
        val decomposed = Normalizer.normalize("Café Crème", Normalizer.Form.NFD)
        assertTrue(matchesSetting("cafe", listOf(decomposed)))
    }

    @Test
    fun allTermsAreRequired() {
        val row = listOf("Settings", "Sync now", "Device token")
        assertTrue(matchesSetting("sync token", row))
        assertFalse(matchesSetting("sync weather", row))
        assertFalse(matchesSetting("device calendar", row))
    }

    @Test
    fun unrelatedRowsDoNotMatch() {
        val appearance = listOf("모양", "화면 모드", "시스템", "라이트", "다크", "색상 테마", "테마 가져오기", "언어")
        assertFalse(matchesSetting("캘린더", appearance))
        assertFalse(matchesSetting("token", appearance))
        val calendar = listOf("캘린더", "일정")
        assertFalse(matchesSetting("테마", calendar))
    }

    @Test
    fun trimsAndIgnoresCase() {
        assertTrue(matchesSetting("  EDITOR  ", listOf("Editor", "Font")))
        assertTrue(matchesSetting("SpElLiNg", listOf("Check spelling")))
    }
}
