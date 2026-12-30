package rocks.wrench.nod.ui

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class LicencesTest {
    @Test
    fun every_notice_has_a_name_and_a_text() {
        val notices = notices(File("src/main/assets/notices.txt").readText())
        assertTrue(notices.all { it.names.isNotBlank() && it.paragraphs.first().isNotBlank() })
        val apache = notices.single { "com.squareup.okhttp3" in it.names && "androidx.core" in it.names }
        assertEquals("Apache License\nVersion 2.0, January 2004\nhttp://www.apache.org/licenses/", apache.paragraphs[0])
    }

    @Test
    fun lines_broken_for_a_wide_page_are_joined() {
        val long = "Permission is hereby granted, free of charge, to any person"
        val notice = notices("Intro\n\n\nOne, Two\n====\nCopyright A\nCopyright B\n\n$long\n   obtaining a copy of it\n * first\n * second\n").single()
        assertEquals("One, Two", notice.names)
        assertEquals(listOf("Copyright A\nCopyright B", "$long obtaining a copy of it\n* first\n* second"), notice.paragraphs)
    }
}
