package net.joker1007.bookwall.ui.fastscroll

/** The first character of [text], kept whole when it is a surrogate pair. */
fun initialOf(text: String): String? {
    val trimmed = text.trim()
    if (trimmed.isEmpty()) return null
    return String(Character.toChars(trimmed.codePointAt(0))).uppercase()
}
