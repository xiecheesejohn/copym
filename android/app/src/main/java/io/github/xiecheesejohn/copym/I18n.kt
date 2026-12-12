package io.github.xiecheesejohn.copym

import java.util.Locale

/** Chinese on a Chinese system, English otherwise (like the desktop `t!`). */
val isZh: Boolean get() = Locale.getDefault().language == "zh"

/** Text in the system language. */
fun tr(zh: String, en: String): String = if (isZh) zh else en

/** "line" / "lines" for English counts. */
fun plural(n: Int, word: String): String = if (n == 1) word else word + "s"
