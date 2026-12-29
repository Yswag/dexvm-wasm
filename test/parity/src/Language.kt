package parity

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.TimeoutCancellationException
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.supervisorScope
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.sync.withPermit
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.withTimeoutOrNull
import java.math.BigDecimal
import java.math.BigInteger
import java.math.RoundingMode
import java.nio.charset.Charset
import java.security.MessageDigest
import java.text.DecimalFormat
import java.text.Normalizer
import java.text.SimpleDateFormat
import java.time.Instant
import java.time.LocalDate
import java.time.LocalDateTime
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Calendar
import java.util.Locale
import java.util.TimeZone
import javax.crypto.Cipher
import javax.crypto.Mac
import javax.crypto.spec.IvParameterSpec
import javax.crypto.spec.SecretKeySpec
import kotlin.coroutines.resume
import kotlin.coroutines.resumeWithException
import kotlin.io.encoding.Base64
import kotlin.io.encoding.ExperimentalEncodingApi
import kotlin.time.Duration.Companion.milliseconds

private data class P(val a: Int, val b: String)
private enum class E { ONE, TWO; val lower get() = name.lowercase() }

@OptIn(ExperimentalEncodingApi::class)
fun Group.stdlib(env: Env) {
    check("sequence is lazy") {
        val log = mutableListOf<String>()
        val out = sequenceOf(1, 2, 3, 4).map { log += "m$it"; it * 2 }.filter { log += "f$it"; it > 2 }.take(1).toList()
        "$out $log"
    }
    check("date math") {
        val d = LocalDate.of(2024, 1, 31)
        listOf(d.plusMonths(1), d.minusYears(1), d.plusDays(30), d.dayOfWeek, d.toEpochDay(), d.compareTo(LocalDate.of(2024, 1, 1)), Instant.ofEpochSecond(0)).joinToString("|")
    }
    check("sequence builder is lazy") {
        val log = mutableListOf<Int>()
        val s = sequence { var i = 0; while (true) { log += i; yield(i++) } }
        "${s.take(3).toList()} $log"
    }
    check("generateSequence") { generateSequence(1) { if (it < 50) it * 3 else null }.toList() }
    check("sequence ops") {
        val s = (1..10).asSequence()
        listOf(
            s.drop(2).takeWhile { it < 8 }.toList(), s.flatMap { listOf(it, -it) }.take(4).toList(),
            s.zip(s.drop(1)).first(), s.distinctBy { it % 3 }.toList(), s.mapNotNull { if (it > 8) it else null }.toList(),
            s.partition { it % 2 == 0 }, s.associateWith { it * it }[3], s.joinToString("-", limit = 3), s.last(),
        ).joinToString("|")
    }
    check("collections") {
        val l = listOf(3, 1, 2, 3)
        listOf(
            l.sorted(), l.sortedByDescending { it }, l.distinct(), l.groupBy { it % 2 }, l.associateBy { it }, l.fold(0) { a, b -> a * 10 + b }, l.reduce { a, b -> a - b },
            l.runningFold(0) { a, b -> a + b }, l.zipWithNext(), l.chunked(3), l.windowed(2), l.indexOf(3), l.lastIndexOf(3), l.takeLast(2), l.dropLast(1), l.minOrNull(), l.maxBy { -it },
            l.sumOf { it * 2 }, l.average(), l.count { it == 3 }, l.partition { it > 2 }, l.flatMap { listOf(it, it) }, l.withIndex().toList(), l.reversed(), l.any { it > 2 },
            l - 3, l + 9, l.toSet() union setOf(7), l.toSet() intersect setOf(1, 9), l.toSortedSet(), l.mapIndexed { i, v -> i * v }, l.getOrNull(9), l.elementAtOrElse(9) { -1 }, l.binarySearch(3),
        ).joinToString("|")
    }
    check("collection failures") {
        listOf<() -> Any?>({ emptyList<Int>().first() }, { listOf(1)[3] }, { listOf(1, 2).single() }, { emptyList<Int>().reduce { a, _ -> a } }, { mapOf(1 to 2).getValue(3) }, { emptyList<Int>().max() })
            .map { try { it() } catch (e: Exception) { e.javaClass.simpleName } }
    }
    check("maps") {
        val m = linkedMapOf("b" to 1, "a" to 2)
        m["c"] = 3
        listOf(m, m.toSortedMap(), m.filterValues { it > 1 }, m.mapValues { it.value * 2 }, m.mapKeys { it.key + "!" }, m.entries.first(), m.getOrDefault("z", 9), m.getOrPut("d") { 4 }, m.remove("b"), m.keys, m.values, m.toList(), m.maxByOrNull { it.value }, m + ("e" to 5)).joinToString("|")
    }
    check("mutation") {
        val l = mutableListOf(1, 2, 3, 4, 5)
        l.removeAll { it % 2 == 0 }; l.add(1, 9); l.addAll(listOf(7, 8)); l.removeAt(0); l.retainAll { it > 3 }; l.sortBy { -it }; l.swap(); l.subList(0, 2).clear(); l
    }
    check("concurrent modification") { val l = mutableListOf(1, 2, 3); for (x in l) l.remove(x); l }
    check("arrays") {
        val a = intArrayOf(5, 3, 9)
        listOf(a.indexOfFirst { it == 9 }, a.copyOf(5).toList(), a.sum(), a.contentToString(), arrayOf("x", "y").joinToString(), byteArrayOf(1, -1).map { it.toInt() and 0xff }).joinToString("|")
    }
    check("strings") {
        val s = "  Hello, World 123  "
        listOf(
            s.trim(), s.substringBefore(","), s.substringAfterLast(" "), s.split(" ", ","), s.split(" ", limit = 3), s.replace("l", "L"), s.replaceFirst("l", "_"), s.indexOf("o", 8), s.filter { it.isDigit() },
            s.uppercase(), s.trim().removePrefix("Hel").removeSuffix("23"), s.contains("WORLD", true), s.isBlank(), s.padEnd(22, '.'), "7".padStart(3, '0'), "ab".repeat(2), "a,b;c".split(',', ';'), "x".compareTo("y"),
            s.trim().substring(3, 5), "abc".reversed(), "a-b_c".split(Regex("[-_]")), "%05.2f|%x|%s|%,d".format(Locale.US, 3.14159, 255, null, 1234567), "a\nb\r\nc".lines(), "éa".length, "😀a".length, "😀a"[2],
            "Title Case".replaceFirstChar { it.lowercase() }, "a=b=c".substringAfter("="), "none".substringAfter("="), "aXbX".lastIndexOf('X'), "abc".equals("ABC", true), "  indent\n    more".trimIndent(), "|x\n |y".trimMargin(), "ß".uppercase(), "İ".lowercase().length,
        ).joinToString("|")
    }
    check("numbers") {
        listOf<() -> Any?>(
            { "12".toInt() }, { "1.5".toDouble() }, { "x".toIntOrNull() }, { "x".toInt() }, { " 1".toIntOrNull() }, { "+5".toInt() }, { "1e3".toDouble() }, { "1.5f".toFloatOrNull() }, { 1.0f / 3 }, { 1.0 / 3 }, { 1e7 }, { 1e-4 }, { 100.0f }, { 1.0E10f }, { 123456789.0 },
            { 7 / -2 }, { 7 % -2 }, { (-7).mod(3) }, { (-7).floorDiv(2) }, { Int.MAX_VALUE + 1 }, { 1L shl 40 }, { -1 ushr 28 }, { 3.7.toInt() }, { (-3.5).toLong() }, { Double.NaN.toInt() }, { 2.5.let(Math::round) }, { (-2.5).let(Math::round) }, { kotlin.math.round(2.5) },
            { 255.toString(16) }, { "ff".toInt(16) }, { "zz".toLong(36) }, { 0.1 + 0.2 }, { 1.0f.toString() }, { Float.MIN_VALUE }, { Double.MAX_VALUE }, { 5.coerceIn(1, 3) }, { 'a' + 1 }, { 'a'.code }, { '7'.digitToInt() }, { 300.toByte() }, { 70000.toShort() }, { 3.0.pow() }, { UInt.MAX_VALUE }, { 1 / 0 },
        ).map { try { it() } catch (e: Exception) { e.javaClass.simpleName } }.joinToString("|")
    }
    check("regex") {
        val r = Regex("""(\w+)-(?<num>\d+)(x)?""")
        val m = r.find("ab-12 cd-34x")!!
        listOf(
            m.value, m.groupValues, m.groups[3], m.range, m.destructured.let { (a, b) -> a + b }, r.findAll("a-1 b-2").map { it.value }.toList(), r.replace("a-1 b-2") { it.groupValues[2] }, r.replace("a-1", "$2-$1"),
            r.matches("a-1"), r.containsMatchIn("zz a-1"), r.matchEntire("a-1 "), "a1b22".split(Regex("\\d+")), "a1b22".split(Regex("\\d"), 2), Regex("A", RegexOption.IGNORE_CASE).find("xa")?.range, Regex("^b$", RegexOption.MULTILINE).containsMatchIn("a\nb"), Regex.escape("a.b"), Regex("(?<=a)b(?!c)").findAll("abc ab").count(),
            Regex(".", RegexOption.DOT_MATCHES_ALL).findAll("a\nb").count(), "x.y".replace(".", "-"), Regex("""\p{L}+""").find("1中文a")?.value, Regex("(a)|(b)").find("b")!!.groupValues, r.find("none")?.value, Regex("[^\\x00-\\x7F]").replace("aéb", ""), Regex("a{2,}?").find("aaaa")?.value,
        ).joinToString("|")
    }
    check("regex bad") { Regex("(") }
    check("java regex") {
        val m = java.util.regex.Pattern.compile("(\\d)(\\d)").matcher("a12b34")
        var sb = ""
        while (m.find()) sb += "${m.start()}${m.group(2)};"
        sb + "1a2".replace("\\d".toRegex(), "\\$0".replace("\\", "")) + "a.b".split("\\.".toRegex())
    }
    check("base64") {
        val b = ByteArray(5) { (it * 60).toByte() }
        listOf(Base64.encode(b), Base64.UrlSafe.encode(b), Base64.decode("AAAA").size, String(java.util.Base64.getDecoder().decode("aGk=")), java.util.Base64.getUrlEncoder().withoutPadding().encodeToString(b)).joinToString("|")
    }
    check("base64 bad") { Base64.decode("a") }
    check("java base64 bad") { java.util.Base64.getDecoder().decode("a*==") }
    check("objects") { listOf(P(1, "x"), P(1, "x") == P(1, "x"), P(1, "x").hashCode() == P(1, "x").hashCode(), P(1, "x").copy(b = "y"), E.valueOf("ONE"), E.entries, E.TWO.lower, E.ONE < E.TWO, Pair(1, 2), Triple(1, 2, 3), 1 to null, Unit, "abc".hashCode(), listOf(1, 2).hashCode()).joinToString("|") }
    check("enum valueOf bad") { E.valueOf("NOPE") }
    check("cast bad") { ("x" as Any) as Int }
    check("runCatching") { listOf(runCatching { error("no") }.exceptionOrNull()?.message, runCatching { 1 }.getOrNull(), runCatching { error("x") }.getOrDefault(5), runCatching { 1 }.map { it + 1 }, runCatching { error("y") }.fold({ "ok" }, { "bad" })) }
    check("lazy and use") { val log = mutableListOf<String>(); val l by lazy { log += "init"; 1 }; l + l; java.io.Closeable { log += "closed" }.use { log += "used" }; log }
    check("finally order") { val log = mutableListOf<Int>(); fun f(): Int { try { log += 1; return 1 } finally { log += 2 } }; f(); log }
    check("exception chain") { try { try { error("in") } catch (e: Exception) { throw RuntimeException("out", e) } } catch (e: Exception) { "$e ${e.cause} ${e.cause?.message}" } }
    check("string builder") { buildString { append(1).append('c').append("s").append(1.5f).append(null as String?); insert(0, "<"); setLength(3); appendLine("z") } }
    check("comparators") { listOf(P(2, "a"), P(1, "b"), P(1, "a")).sortedWith(compareBy<P> { it.a }.thenByDescending { it.b }) }
    check("ranges") { listOf((1..5).step(2).toList(), 5 downTo 1, (5 downTo 1 step 2).toList(), 3 in 1..5, 'c' in 'a'..'z', (1 until 1).isEmpty(), (0..<3).toList(), 1.5 in 1.0..2.0, ('a'..'e').joinToString("")) }
}

private fun <T> MutableList<T>.swap() { if (size > 1) { val t = this[0]; this[0] = this[1]; this[1] = t } }
private fun Double.pow() = Math.pow(this, 2.0)

fun Group.coroutines(env: Env) {
    fun <T> go(block: suspend kotlinx.coroutines.CoroutineScope.() -> T): T = runBlocking(block = block)

    check("async await") { go { listOf(1, 2, 3).map { async { delay(5); it * 2 } }.awaitAll() } }
    check("async failure") { go { coroutineScope { val d = async<Int> { throw IllegalStateException("boom") }; d.await() } } }
    check("failure message") { go { try { coroutineScope { async { error("boom") }.await() } } catch (e: IllegalStateException) { e.message } } }
    check("supervisorScope") { go { supervisorScope { val bad = async<Int> { error("x") }; val good = async { 5 }; runCatching { bad.await() }.isFailure.toString() + good.await() } } }
    check("withTimeout") { go { withTimeout(20.milliseconds) { delay(5000); 1 } } }
    check("withTimeout is a cancellation") { go { try { withTimeout(20.milliseconds) { delay(5000) } } catch (e: CancellationException) { e is TimeoutCancellationException } } }
    check("withTimeoutOrNull") { go { listOf(withTimeoutOrNull(20.milliseconds) { delay(5000); 1 }, withTimeoutOrNull(5000.milliseconds) { 2 }) } }
    check("timeout runs finally") { go { val log = mutableListOf<String>(); withTimeoutOrNull(20.milliseconds) { try { delay(5000) } finally { log += "finally" } }; log } }
    check("CompletableDeferred") { go { val d = CompletableDeferred<Int>(); launch { delay(5); d.complete(3) }; listOf(d.await(), d.isCompleted, d.complete(4)) } }
    check("CompletableDeferred failure") { go { val d = CompletableDeferred<Int>(); d.completeExceptionally(java.io.IOException("io")); d.await() } }
    check("suspendCancellable") { go { suspendCancellableCoroutine { it.resume(8) } } }
    check("suspendCancellable failure") { go { suspendCancellableCoroutine<Int> { it.resumeWithException(java.io.IOException("x")) } } }
    check("launch order") { go { val log = mutableListOf<Int>(); coroutineScope { launch { delay(30); log += 3 }; launch { log += 1 }; launch { delay(10); log += 2 } }; log += 4; log } }
    check("cancel") { go { val log = mutableListOf<String>(); val j = launch { try { delay(5000); log += "no" } finally { log += "cancelled" } }; delay(10); j.cancel(); j.join(); log += "${j.isCancelled}"; log } }
    check("mutex") { go { val m = Mutex(); var n = 0; coroutineScope { repeat(5) { launch { m.withLock { val x = n; delay(1); n = x + 1 } } } }; n } }
    check("semaphore") { go { val s = Semaphore(2); (1..4).map { async { s.withPermit { delay(1); it } } }.awaitAll() } }
}

fun Group.platform(env: Env) {
    check("formatter parse") {
        listOf<() -> Any?>(
            { LocalDate.parse("2024-02-29") }, { LocalDate.parse("2023-02-29") }, { LocalDateTime.parse("2024-01-02T03:04:05") }, { Instant.parse("2024-01-02T03:04:05.678Z").toEpochMilli() },
            { LocalDate.parse("2 Jan 2024", DateTimeFormatter.ofPattern("d MMM yyyy", Locale.ENGLISH)) }, { LocalDateTime.parse("2024/01/02 3:04 PM", DateTimeFormatter.ofPattern("yyyy/MM/dd h:mm a", Locale.ENGLISH)) },
            { LocalDate.parse("January 5, 2024", DateTimeFormatter.ofPattern("MMMM d, yyyy", Locale.ENGLISH)) }, { LocalDate.parse("x", DateTimeFormatter.ISO_LOCAL_DATE) }, { LocalDate.parse("20240102", DateTimeFormatter.BASIC_ISO_DATE) },
        ).map { try { it() } catch (e: Exception) { e.javaClass.simpleName } }.joinToString("|")
    }
    check("formatter format") {
        val t = Instant.ofEpochMilli(1709964245678).atZone(ZoneId.of("Asia/Tokyo"))
        listOf("yyyy-MM-dd HH:mm:ss.SSS", "EEE, d MMM yy hh:mm a", "EEEE MMMM", "yyyy-MM-dd'T'HH:mm:ssXXX", "D H k K 'q'", "yyyyMMdd Z").map { DateTimeFormatter.ofPattern(it, Locale.ENGLISH).format(t) } + listOf(DateTimeFormatter.ISO_INSTANT.format(t), DateTimeFormatter.RFC_1123_DATE_TIME.format(t), t)
    }
    check("zones") { listOf("Asia/Taipei", "America/New_York", "Europe/London", "GMT+8", "UTC").map { LocalDateTime.parse("2024-07-01T12:00:00").atZone(ZoneId.of(it)).toInstant() } }
    check("SimpleDateFormat") {
        fun f(p: String, l: Locale = Locale.ENGLISH) = SimpleDateFormat(p, l).apply { timeZone = TimeZone.getTimeZone("UTC") }
        listOf<() -> Any?>(
            { f("yyyy-MM-dd").parse("2024-01-02")!!.time }, { f("MMM d, yyyy").parse("Feb 3, 2024")!!.time }, { f("yyyy-MM-dd'T'HH:mm:ss.SSS'Z'").parse("2024-01-02T03:04:05.006Z")!!.time }, { f("yyyy-MM-dd'T'HH:mm:ssZ").parse("2024-01-02T03:04:05+0800")!!.time }, { f("yyyy-MM-dd'T'HH:mm:ssXXX").parse("2024-01-02T03:04:05+08:00")!!.time },
            { f("yyyy-MM-dd").parse("nope") }, { f("yyyy-MM-dd").parse("2024-13-45")!!.time }, { f("yyyy-MM-dd").parse("2024-01-02 trailing")!!.time }, { f("EEE, dd MMM yyyy HH:mm:ss z").format(java.util.Date(0)) }, { f("hh:mm a").parse("03:04 PM")!!.time }, { f("yy/M/d").parse("24/1/2")!!.time }, { f("yyyy年MM月dd日", Locale.CHINA).parse("2024年01月02日")!!.time },
        ).map { try { it() } catch (e: Exception) { e.javaClass.simpleName } }.joinToString("|")
    }
    check("Calendar") {
        val c = Calendar.getInstance(TimeZone.getTimeZone("UTC")).apply { timeInMillis = 0; add(Calendar.MONTH, 13); set(Calendar.DAY_OF_MONTH, 5); set(Calendar.HOUR_OF_DAY, 7) }
        listOf(c.timeInMillis, c.get(Calendar.YEAR), c.get(Calendar.MONTH), c.get(Calendar.DAY_OF_WEEK), c.get(Calendar.DAY_OF_YEAR))
    }
    val key = "0123456789abcdef".toByteArray()
    fun crypt(name: String, mode: Int, data: ByteArray, iv: ByteArray? = key) =
        Cipher.getInstance(name).apply { init(mode, SecretKeySpec(key, name.substringBefore("/")), iv?.let(::IvParameterSpec)) }.doFinal(data)
    check("AES CBC") { crypt("AES/CBC/PKCS5Padding", 1, "hello world".toByteArray()).let { it to String(crypt("AES/CBC/PKCS5Padding", 2, it)) }.let { (a, b) -> a.joinToString("") { x -> "%02x".format(x) } + b } }
    check("AES ECB") { crypt("AES/ECB/PKCS5Padding", 1, "hello".toByteArray(), null) }
    check("AES CTR") { crypt("AES/CTR/NoPadding", 1, "hello".toByteArray()) }
    check("AES bad padding") { crypt("AES/CBC/PKCS5Padding", 2, ByteArray(16)) }
    check("AES bad length") { crypt("AES/CBC/PKCS5Padding", 2, ByteArray(5)) }
    check("AES no padding") { crypt("AES/CBC/NoPadding", 1, ByteArray(16)) }
    check("DES") { Cipher.getInstance("DES/ECB/PKCS5Padding").apply { init(1, SecretKeySpec(key.copyOf(8), "DES")) }.doFinal("hello".toByteArray()) }
    check("cipher unknown") { Cipher.getInstance("NOPE/CBC/PKCS5Padding") }
    check("digests") { listOf("MD5", "SHA-1", "SHA-256", "SHA-512").map { a -> MessageDigest.getInstance(a).digest("x".toByteArray()).joinToString("") { "%02x".format(it) } } }
    check("digest unknown") { MessageDigest.getInstance("NOPE") }
    check("hmac") { Mac.getInstance("HmacSHA256").apply { init(SecretKeySpec(key, "HmacSHA256")) }.doFinal("x".toByteArray()) }
    check("charsets") {
        listOf("GBK", "Big5", "Shift_JIS", "EUC-KR", "UTF-16LE", "UTF-16", "ISO-8859-1", "windows-1252", "US-ASCII").map { n -> "中é".toByteArray(Charset.forName(n)).joinToString("") { "%02x".format(it) } }
    }
    check("charset decode") { listOf(String(byteArrayOf(-42, -48), Charset.forName("GBK")), String(byteArrayOf(-1, 65), Charsets.UTF_8), String(byteArrayOf(65, -23), Charsets.ISO_8859_1), Charset.forName("gb2312").name(), Charsets.UTF_8) }
    check("charset unknown") { Charset.forName("nope") }
    check("BigInteger") { BigInteger("123456789012345678901234567890").let { listOf(it.mod(BigInteger("97")), it.pow(2), it.modPow(BigInteger.TEN, BigInteger("1000007")), it.toString(36), it.bitLength(), it.negate().toByteArray().size, BigInteger("ff", 16), it.shiftRight(60), it.toLong(), it.signum()) } }
    check("BigDecimal") { listOf(BigDecimal("1.10").add(BigDecimal("2.205")), BigDecimal("1.10").stripTrailingZeros(), BigDecimal("1E+3").toPlainString(), BigDecimal("2.50").setScale(1, RoundingMode.HALF_EVEN), BigDecimal("1.0") == BigDecimal("1.00"), BigDecimal("1.0").compareTo(BigDecimal("1.00"))) }
    check("DecimalFormat") { val s = java.text.DecimalFormatSymbols(Locale.US); listOf("#.##", "0.00", "#,##0.#", "000", "#", "0.###", "#%").map { DecimalFormat(it, s).format(1234.565) } + listOf(1.0, 0.5, -2.345).map { DecimalFormat("#.##", s).format(it) } }
    check("Normalizer") { Normalizer.normalize("éﬁ", Normalizer.Form.NFKD).length }
    check("Locale") { listOf(Locale("zh", "TW"), Locale.forLanguageTag("zh-Hant-TW").script, Locale.forLanguageTag("pt-BR").country, Locale.US.toLanguageTag(), Locale("en").getDisplayLanguage(Locale.ENGLISH), Locale.JAPAN.language).joinToString("|") }
    check("streams") { "a\nb".byteInputStream().bufferedReader().use { it.readText() } }
    check("random with a seed") { java.util.Random(42).let { listOf(it.nextInt(), it.nextInt(100), it.nextLong(), it.nextDouble(), it.nextBoolean()) } }
    check("CRC32") { java.util.zip.CRC32().apply { update("hello".toByteArray()) }.value }
    check("String.format") { listOf(String.format("%03d|%-5s|%5s|%.3f|%e|%X|%c|%b|%%|%o|%+d", 7, "a", "b", 1.0005, 12345.678, 255, 'c', true, 8, 5), String.format("%2\$s %1\$s", "a", "b"), String.format("%08.3f", 3.14159)) }
    check("String.format bad") { String.format("%d", "x") }
}
