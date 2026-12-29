package parity

import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.KSerializer
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.Transient
import kotlinx.serialization.descriptors.PrimitiveKind
import kotlinx.serialization.descriptors.PrimitiveSerialDescriptor
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNames
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.JsonTransformingSerializer
import kotlinx.serialization.json.add
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.decodeFromJsonElement
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.encodeToJsonElement
import kotlinx.serialization.json.int
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray
import kotlinx.serialization.json.putJsonObject
import kotlinx.serialization.builtins.ListSerializer
import org.jsoup.Jsoup
import org.jsoup.nodes.Document
import org.jsoup.nodes.Element
import org.jsoup.parser.Parser
import org.jsoup.safety.Safelist

@Serializable
enum class Status { @SerialName("on") ON, OFF }

@Serializable
data class Item(val id: Int, val name: String = "none", val score: Double? = null, val status: Status = Status.OFF)

@OptIn(ExperimentalSerializationApi::class)
@Serializable
data class Wide(
    @SerialName("the_id") val id: Long,
    @JsonNames("alt", "other") val title: String = "untitled",
    val tags: List<String> = emptyList(),
    val map: Map<String, Int> = emptyMap(),
    val nested: Item? = null,
    val flag: Boolean = false,
    val ratio: Float = 0f,
    @Transient val local: Int = 7,
)

@Serializable
sealed interface Shape {
    @Serializable @SerialName("circle")
    data class Circle(val r: Int) : Shape

    @Serializable @SerialName("square")
    data class Square(val side: Int = 1) : Shape

    @Serializable @SerialName("none")
    data object Nothing : Shape
}

@Serializable
data class Box<T>(val data: T, val next: Box<T>? = null)

object HexInt : KSerializer<Int> {
    override val descriptor = PrimitiveSerialDescriptor("HexInt", PrimitiveKind.STRING)
    override fun deserialize(decoder: Decoder) = decoder.decodeString().toInt(16)
    override fun serialize(encoder: Encoder, value: Int) = encoder.encodeString(value.toString(16))
}

@Serializable
data class Hex(@Serializable(HexInt::class) val value: Int)

object OneOrMany : JsonTransformingSerializer<List<String>>(ListSerializer(kotlinx.serialization.serializer<String>())) {
    override fun transformDeserialize(element: JsonElement) = if (element is JsonArray) element else JsonArray(listOf(element))
}

@Serializable
data class Many(@Serializable(OneOrMany::class) val names: List<String>)

@JvmInline
@Serializable
value class Id(val raw: String)

@Serializable
data class WithId(val id: Id, val ids: List<Id> = emptyList())

@OptIn(ExperimentalSerializationApi::class)
fun Group.json(env: Env) {
    val strict = Json
    val loose = Json {
        ignoreUnknownKeys = true
        isLenient = true
        coerceInputValues = true
        explicitNulls = false
    }
    check("defaults") { strict.decodeFromString<Item>("""{"id":1}""") }
    check("nullable") { strict.decodeFromString<Item>("""{"id":1,"score":null}""") }
    check("missing required") { strict.decodeFromString<Item>("""{"name":"x"}""") }
    check("unknown key strict") { strict.decodeFromString<Item>("""{"id":1,"zzz":2}""") }
    check("unknown key loose") { loose.decodeFromString<Item>("""{"id":1,"zzz":{"a":[1,{"b":2}]}}""") }
    check("quoted number") { strict.decodeFromString<Item>("""{"id":"12","score":"1.5"}""") }
    check("number as string strict") { strict.decodeFromString<Item>("""{"id":1,"name":5}""") }
    check("number as string loose") { loose.decodeFromString<Item>("""{"id":1,"name":5}""") }
    check("unquoted loose") { loose.decodeFromString<Item>("""{id:1,name:plain text}""") }
    check("bool loose from string") { loose.decodeFromString<Wide>("""{"the_id":1,"flag":"true"}""") }
    check("fraction as int") { strict.decodeFromString<Item>("""{"id":1.5}""") }
    check("int overflow") { strict.decodeFromString<Item>("""{"id":99999999999}""") }
    check("null for a default, strict") { strict.decodeFromString<Item>("""{"id":1,"name":null}""") }
    check("null for a default, coerced") { loose.decodeFromString<Item>("""{"id":1,"name":null,"status":"bogus"}""") }
    check("enum by serial name") { strict.decodeFromString<Item>("""{"id":1,"status":"on"}""") }
    check("enum unknown") { strict.decodeFromString<Item>("""{"id":1,"status":"ON"}""") }
    check("everything") {
        strict.decodeFromString<Wide>("""{"the_id":9007199254740993,"other":"T","tags":["a","b"],"map":{"x":1,"y":2},"nested":{"id":3},"flag":true,"ratio":0.1}""")
    }
    check("encode omits defaults") { strict.encodeToString(Wide(1, tags = listOf("q\"\\\n\u0001/é"))) }
    check("encode with defaults") { Json { encodeDefaults = true }.encodeToString(Wide(1)) }
    check("encode explicitNulls false") { Json { encodeDefaults = true; explicitNulls = false }.encodeToString(Item(1)) }
    check("pretty") { Json { prettyPrint = true }.encodeToString(Wide(1, tags = listOf("a", "b"), nested = Item(2))) }
    check("polymorphic decode") { strict.decodeFromString<List<Shape>>("""[{"type":"circle","r":2},{"type":"square"},{"type":"none"}]""") }
    check("polymorphic encode") { strict.encodeToString<List<Shape>>(listOf(Shape.Circle(2), Shape.Square(), Shape.Nothing)) }
    check("polymorphic unknown") { strict.decodeFromString<Shape>("""{"type":"hexagon"}""") }
    check("generic") { strict.decodeFromString<Box<List<Int>>>("""{"data":[1,2],"next":{"data":[3]}}""") }
    check("custom serializer") { strict.decodeFromString<Hex>("""{"value":"ff"}""").toString() + strict.encodeToString(Hex(255)) }
    check("transforming") { listOf("""{"names":"a"}""", """{"names":["a","b"]}""").map { strict.decodeFromString<Many>(it) } }
    check("value class") { strict.decodeFromString<WithId>("""{"id":"x","ids":["y"]}""").toString() + strict.encodeToString(WithId(Id("z"))) }
    check("map with int keys") { strict.decodeFromString<Map<Int, String>>("""{"1":"a","2":"b"}""") }
    check("nullable elements") { strict.decodeFromString<List<Int?>>("[1,null,3]") }
    check("trailing comma") { strict.decodeFromString<List<Int>>("[1,2,]") }
    check("garbage behind") { strict.decodeFromString<List<Int>>("[1] x") }
    check("empty input") { strict.decodeFromString<Item>("") }
    check("escapes") { strict.decodeFromString<List<String>>("""["\u4e2d\n\t\"\/","\ud83d\ude00"]""") }

    val element = strict.parseToJsonElement("""{"a":1,"b":"2","c":null,"d":[true,1.50,"x"],"e":{"f":{}},"n":"null","big":12345678901234567890}""")
    check("element toString") { element }
    check("element access") {
        val o = element.jsonObject
        listOf(
            o["a"]!!.jsonPrimitive.int, o["b"]!!.jsonPrimitive.int, o["b"]!!.jsonPrimitive.isString, o["c"] is JsonNull, o["c"]!!.jsonPrimitive.contentOrNull,
            o["d"]!!.jsonArray.size, o["d"]!!.jsonArray[0].jsonPrimitive.booleanOrNull, o["d"]!!.jsonArray[1].jsonPrimitive.doubleOrNull,
            o["d"]!!.jsonArray[2].jsonPrimitive.intOrNull, o["zz"], o.keys, o["n"]!!.jsonPrimitive.contentOrNull, o["big"]!!.jsonPrimitive.content, "e" in o,
        )
    }
    check("element wrong kind") { element.jsonArray }
    check("element int of text") { element.jsonObject["d"]!!.jsonArray[2].jsonPrimitive.int }
    check("element long overflow") { element.jsonObject["big"]!!.jsonPrimitive.long }
    check("element equality") { strict.parseToJsonElement("""{"x":1,"y":2}""") == strict.parseToJsonElement("""{"y":2,"x":1}""") }
    check("build") {
        buildJsonObject {
            put("s", "t"); put("i", 1); put("b", true); put("n", JsonNull); put("nul", null as String?)
            putJsonArray("arr") { add(JsonPrimitive(1)); add("two") }
            putJsonObject("obj") { put("d", 1.0) }
        }.toString() + buildJsonArray { add(JsonPrimitive(3L)) }
    }
    check("encodeToJsonElement") { strict.encodeToJsonElement(Item(1, "x", 2.0, Status.ON)) }
    check("decodeFromJsonElement") { loose.decodeFromJsonElement<Item>(JsonObject(mapOf("id" to JsonPrimitive(4), "u" to JsonNull))) }
    check("doubles") { strict.encodeToString(listOf(1.0, 1e21, 1.0E-5, 100.0, 0.1f.toDouble())) }
    check("nan") { strict.encodeToString(Double.NaN) }
    check("message mentions the field") { try { strict.decodeFromString<Item>("{}") } catch (e: Exception) { e.message!!.contains("'id'") } }
}

fun Group.html(env: Env) {
    val page = """
        <html><head><title> The  Title </title><base href="https://cdn.example.com/dir/"></head><body class="x y">
        <div id=main class="box big" data-id="7" data-Two-Words="v">Hello <b>big</b>
           world<br>next&nbsp;line <!-- note --><p>para one</p><p class="odd">para <i>two</i></p></div>
        <ul><li>1</li><li class=sel>2</li><li>3</li><li>4</li></ul>
        <a href="page?a=1&amp;b=2">rel</a><a href="/root">root</a><a href="">empty</a><a>none</a><a href="//other.com/x">proto</a>
        <img src="i.jpg" data-src=" lazy.png "><script>var a = "<p>x</p>";</script><style>p{}</style>
        <table><tr><td>c1<td>c2</table><textarea> keep
          this </textarea><input value="v" disabled><pre>  a
           b </pre></body></html>
    """.trimIndent()
    val doc = Jsoup.parse(page, "https://example.com/base/")
    fun select(css: String) = doc.select(css).joinToString("|") { it.tagName() + ":" + it.ownText() }

    check("title") { "[${doc.title()}]" }
    check("location and baseUri") { "${doc.location()} ${doc.baseUri()} ${doc.body().baseUri()}" }
    check("absUrl") { doc.select("a").map { it.absUrl("href") + "~" + it.attr("abs:href") } }
    check("absUrl without base") { Jsoup.parse("<a href=x>").selectFirst("a")!!.absUrl("href") }
    check("location of a response") {
        env.client.newCall(okhttp3.Request.Builder().url("${env.base}/redirect?to=/html/page").build()).execute().use {
            val d = Jsoup.parse(it.body.string(), it.request.url.toString())
            "${d.location()} ${d.selectFirst("a")!!.absUrl("href")}"
        }
    }
    check("text") { doc.select("#main").text() }
    check("ownText") { doc.selectFirst("#main")!!.ownText() }
    check("wholeText") { doc.selectFirst("#main")!!.wholeText() }
    check("text of pre and textarea") { doc.select("pre, textarea").map { "[${it.text()}][${it.wholeText()}]" } }
    check("body text") { doc.body().text() }
    check("script data") { doc.selectFirst("script")!!.let { "${it.data()}|${it.html()}|${it.text()}" } }
    check("html") { doc.selectFirst("#main")!!.html() }
    check("outerHtml") { doc.selectFirst("ul")!!.outerHtml() }
    check("whole document") { doc.outerHtml() }
    check("attributes") { doc.selectFirst("#main")!!.let { "${it.attributes()}|${it.dataset()}|${it.attr("DATA-ID")}|${it.hasAttr("nope")}|${it.className()}|${it.classNames()}" } }
    check("untrimmed attribute") { doc.selectFirst("img")!!.let { "[${it.attr("data-src")}] ${it.absUrl("data-src")}" } }
    for (css in listOf(
        "li:eq(1)", "li:lt(2)", "li:gt(1)", "li:first-child", "li:last-child", "li:nth-child(2n+1)", "li:nth-of-type(2)", "li:not(.sel)", "li + li.sel", "li.sel ~ li",
        "ul > li", "body > div p", "div.box.big", "[data-id]", "[data-id=7]", "[class^=bo]", "[class$=big]", "[class*=ox]", "a[href~=^/]", "a[href!=/root]", "[^data-]",
        "p:contains(TWO)", "p:containsOwn(two)", "li:matches([34])", "li:matchesOwn(^1$)", "div:has(> p.odd)", "p, li.sel", "*:containsData(var a)", "td", "input[disabled]",
        ":root > body > ul", "li:is(.sel, :first-child)", "p:nth-last-child(1)", "div p:only-of-type", "#main > *", "UL LI", "p:empty, a:empty", "b, i", "body :header", "li:contains(1), li:contains(3)",
    )) check("select $css") { select(css) }
    check("select bad") { doc.select("li:bogus(") }
    check("selectFirst none") { doc.selectFirst("nothing") }
    check("relatives") {
        val li = doc.selectFirst("li.sel")!!
        listOf(li.previousElementSibling()?.text(), li.nextElementSibling()?.text(), li.parent()?.tagName(), li.siblingElements().size, li.parents().map { it.tagName() }, li.closest("body")?.tagName())
    }
    check("elements") { doc.select("li").let { listOf(it.eachText(), it.first()?.text(), it.last()?.text(), it.not(".sel").size, it.attr("class")) } }
    check("eachAttr") { doc.select("a").eachAttr("href") }
    check("nodes") { doc.selectFirst("#main")!!.childNodes().map { it.nodeName() } }
    check("textNodes") { doc.selectFirst("#main")!!.textNodes().map { "[${it.text()}]" } }
    check("edit") {
        val e = Jsoup.parseBodyFragment("<div><p>a</p><p>b</p></div>").selectFirst("div")!!
        e.select("p").first()!!.remove()
        e.append("<i>c</i>").prepend("t<br>").selectFirst("i")!!.attr("k", "a\"b&c")
        e.selectFirst("br")!!.after("node")
        e.outerHtml()
    }
    check("entities") { Jsoup.parse("<p>&lt;&amp;&copy;&#x4e2d;&hellip;&notanentity;&nbsp;x</p>").selectFirst("p")!!.let { "${it.text()}|${it.html()}" } }
    check("unescapeEntities") { Parser.unescapeEntities("a&amp;b&quot;&#39;&eacute;", false) }
    check("xml") {
        val x = Jsoup.parse("<?xml version=\"1.0\"?><Feed><Item Id=\"1\">T<br/></Item><link>http://x</link></Feed>", "", Parser.xmlParser())
        "${x.select("Item").attr("Id")}|${x.select("link").text()}|${x.outerHtml()}"
    }
    check("broken html") { Jsoup.parse("<div><p>one<div>two</p></div><li>x<li>y").body().html() }
    check("fragment") { Jsoup.parseBodyFragment("<td>x</td><b>y").body().html() }
    check("traverse order") { doc.select("ul, p, b").map(Element::tagName) }
    check("getElementsBy") { "${doc.getElementsByClass("odd").size} ${doc.getElementsByTag("li").size} ${doc.getElementById("main")?.tagName()}" }
    check("clone") { doc.clone().apply { this.select("li").forEach { it.remove() } }.select("li").size.toString() + doc.select("li").size }
    check("Document type") { (doc as Any) is Document }
    check("template and noscript") {
        val d = Jsoup.parse("<body><template id=t><img src=a><template><p>in</p></template></template><noscript><img src=b></noscript>")
        "${d.select("img").eachAttr("src")} ${d.select("template p").text()} ${d.body().html()}"
    }
    check("wide spaces") { Jsoup.parse("<p>\u3000中 \u00a0 文\u200b\u3000</p>").selectFirst("p")!!.let { "[${it.text()}][${it.ownText()}][${it.html()}]" } }
    check("text boundaries") { Jsoup.parse("<body>a<img src=x>b<button>c</button>d<span><div>e</div></span>f<select><option>g<option>h</select>i<iframe>j</iframe>k").body().text() }
    check("node identity") {
        val li = doc.select("li")
        listOf(li[0] == doc.selectFirst("li"), li[0] == li[1], li.indexOf(doc.selectFirst("li.sel")), setOf(li[0], doc.selectFirst("li")).size, li[0].parent() == li[1].parent())
    }
    check("node strings") {
        val p = Jsoup.parse("<!doctype html><!-- c --><div>a &amp; <b>b</b><script>x<y</script></div>")
        "$p|${p.selectFirst("div")!!.childNodes()}|${p.select("b, div")}|${p.childNodes().map { it.nodeName() }}|${p.selectFirst("html")!!.parent()?.nodeName()}"
    }
    check("svg") { Jsoup.parse("<div><svg viewBox='0 0 1 1'><g><path d='M0'></path></g><text>t</text></svg>x</div>").selectFirst("div")!!.let { "${it.text()}|${it.outerHtml()}|${it.select("path").size}" } }
    check("inline and nested printing") { Jsoup.parse("<div><a href=x><span>a</span></a><a><div>b</div></a>tail<p> c <b> d </b> e</p>\n\n<custom>x</custom><custom><p>y</p></custom><!--z--><pre>\n1\n <i>2</i></pre></div>").body().html() }
    check("clean") { Jsoup.clean("<p>a &amp; <b>b</b></p> <script>x</script><br>c &lt;", Safelist.none()) }
    check("xml document") {
        val x = Jsoup.parse("<?xml version='1.0'?>\n<!DOCTYPE r>\n<r a='1&amp;\"'><!-- c --><i>x</i><i>y</i> <media:content url=\"u\"/><e></e></r>", "", Parser.xmlParser())
        "${x.outerHtml()}|${x.text()}|${x.select("media|content").attr("url")}|${x.select("i").eachText()}|${x.selectFirst("r")!!.tagName()}"
    }
    check("create and prepend") {
        val d = Jsoup.parse("<table><tbody><tr><td>x</td></tr></tbody></table>", "https://a.b/")
        d.selectFirst("tr")!!.prependElement("td").attr("k", "v")
        "${d.select("tr").html()} ${d.createElement("td").outerHtml()}"
    }
    for (css in listOf("li:nth-last-of-type(2)", "li:nth-child(-n+2)", "ul:has(+ a)", "li:has(~ .sel)", "ul, li:eq(0), ul li", "a[href]:not([href=''])", "[href=\"/root\"]", "div#main.box > p + p.odd > i", "li:contains(1) + li", "> li", "td:contains(c2)", "p:matches((?i)PARA\\s+two)", "a:gt(1):lt(4)", "[abs:href^=https://other]", "li:not(:contains(1), .sel)", "img[data-src$=png]", "*|li", "html > head > title"))
        check("select $css") { select(css) }
    for (css in listOf("a[", "li >", "", "li:eq(x)", "div,,p", ":contains()", "a[href~=(]")) check("select bad $css") { select(css) }
    check("select inside elements") { doc.select("ul").select("> li").size.toString() + doc.selectFirst("ul")!!.select("> li, > .sel").eachText() + doc.selectFirst("ul")!!.select("body li").size }
}