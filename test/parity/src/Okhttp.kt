package parity

import okhttp3.Authenticator
import okhttp3.CacheControl
import okhttp3.Cookie
import okhttp3.CookieJar
import okhttp3.Credentials
import okhttp3.FormBody
import okhttp3.Headers
import okhttp3.Headers.Companion.headersOf
import okhttp3.HttpUrl
import okhttp3.HttpUrl.Companion.toHttpUrl
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import okhttp3.Interceptor
import okhttp3.MediaType
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.MediaType.Companion.toMediaTypeOrNull
import okhttp3.MultipartBody
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody
import okhttp3.RequestBody.Companion.toRequestBody
import okhttp3.Response
import okhttp3.ResponseBody.Companion.toResponseBody
import okio.BufferedSink
import java.io.IOException
import kotlin.time.Duration.Companion.hours
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds

private class Log(val name: String, val lines: MutableList<String>) : Interceptor {
    override fun intercept(chain: Interceptor.Chain): Response {
        val request = chain.request()
        lines += "$name>${request.method} ${request.url.encodedPath} conn=${chain.connection() != null}"
        val response = chain.proceed(request.newBuilder().addHeader("X-Trace", name).build())
        lines += "$name<${response.code} ${response.request.url.encodedPath} ${response.request.headers.values("X-Trace")}"
        return response
    }
}

private class Rewrite(val value: String) : Interceptor {
    override fun intercept(chain: Interceptor.Chain) =
        chain.proceed(chain.request()).newBuilder().header("Cache-Control", value).build()
}

private fun OkHttpClient.fetch(url: String, block: Request.Builder.() -> Unit = {}): Response =
    newCall(Request.Builder().url(url).apply(block).build()).execute()

private fun Response.text() = use { it.body.string() }

private fun Response.summary(): String {
    val links = "cache=${cacheResponse?.code} network=${networkResponse?.code}"
    return "$code ${text()} $links"
}

/** Where a response came from, hop by hop. */
private fun Response.trail(): String {
    val hops = generateSequence(this) { it.priorResponse }
    return hops.joinToString(" <- ") { "${it.code} ${it.request.method} ${it.request.url}" }
}

fun Group.okhttp(env: Env) {
    val base = env.base
    val client = env.client
    val tag = "run" // each path has a counter of its own on the server

    check("interceptor order") {
        val lines = mutableListOf<String>()
        client.newBuilder()
            .addInterceptor(Log("app1", lines)).addInterceptor(Log("app2", lines))
            .addNetworkInterceptor(Log("net1", lines)).addNetworkInterceptor(Log("net2", lines))
            .build().fetch("$base/echo?order").close()
        lines
    }
    check("interceptor order over a redirect") {
        val lines = mutableListOf<String>()
        client.newBuilder().addInterceptor(Log("app", lines)).addNetworkInterceptor(Log("net", lines))
            .build().fetch("$base/redirect?to=/echo").close()
        lines
    }
    check("proceed twice") {
        val lines = mutableListOf<String>()
        val retry = Interceptor { chain ->
            chain.proceed(chain.request()).close()
            chain.proceed(chain.request())
        }
        client.newBuilder().addInterceptor(retry).addInterceptor(Log("app", lines))
            .addNetworkInterceptor(Log("net", lines)).build().fetch("$base/echo?twice").close()
        lines
    }
    check("interceptor answers without the network") {
        client.newBuilder().addInterceptor { chain ->
            Response.Builder().request(chain.request()).protocol(okhttp3.Protocol.HTTP_1_1)
                .code(203).message("Made up").body("local".toResponseBody("text/x-test".toMediaType())).build()
        }.build().fetch("$base/echo").use {
            "${it.code} ${it.message} ${it.body.contentType()} ${it.body.string()} ${it.networkResponse}"
        }
    }
    check("newBuilder keeps settings") {
        val one = client.newBuilder().followRedirects(false).build()
        val two = one.newBuilder().build()
        "${two.followRedirects} ${client.followRedirects} ${client.newBuilder().cache(null).build().cache}"
    }

    check("redirect trail") { client.fetch("$base/redirect?to=/echo%3Fa%3D1").use { it.trail() } }
    check("redirect request url") {
        client.fetch("$base/redirect?to=/serial/42").use {
            "${it.request.url.pathSegments} ${it.isRedirect} ${it.priorResponse?.isRedirect}"
        }
    }
    check("redirect drops the fragment") {
        client.fetch("$base/redirect?to=/echo#frag").use { it.request.url.fragment }
    }
    check("no redirect keeps the fragment") { client.fetch("$base/echo?x#frag").use { "${it.request.url} ${it.priorResponse}" } }
    check("escaping is not a redirect") { client.fetch("$base/echo?q=a%20b&r=[x]|y'z").use { it.trail() } }
    check("post becomes get after 302") {
        client.fetch("$base/redirect?to=/echo") {
            post("body".toRequestBody("text/plain".toMediaType())).header("Authorization", "secret").header("X-Keep", "1")
        }.use { "${it.trail()} ${it.request.body} ${it.request.header("X-Keep")} ${it.request.header("Authorization")}" }
    }
    check("followRedirects(false)") {
        client.newBuilder().followRedirects(false).build().fetch("$base/redirect?to=/echo").use {
            "${it.code} ${it.isRedirect} ${it.header("Location")} ${it.request.url} ${it.priorResponse}"
        }
    }
    check("tags survive a redirect") {
        client.fetch("$base/redirect?to=/echo") { tag(String::class.java, "mark") }.use { it.request.tag(String::class.java) }
    }
    check("network interceptor resets the request") {
        client.newBuilder().addNetworkInterceptor { chain ->
            val request = chain.request()
            chain.proceed(request.newBuilder().header("X-Hop", "1").build()).newBuilder().request(request).build()
        }.build().fetch("$base/redirect?to=/serial/7").use { "${it.request.url} ${it.request.header("X-Hop")}" }
    }
    check("response.request is the user's request") {
        client.newBuilder().addNetworkInterceptor { it.proceed(it.request().newBuilder().header("X-Net", "1").build()) }
            .build().fetch("$base/echo?user").use { "${it.request.header("X-Net")} ${it.networkResponse?.request?.header("X-Net")}" }
    }

    check("cache: max-age hit") {
        val calls = mutableListOf<String>()
        val c = client.newBuilder().addNetworkInterceptor(Log("net", calls)).build()
        val url = "$base/count/$tag-fresh?cc=max-age%3D3600"
        listOf(c.fetch(url).summary(), c.fetch(url).summary(), calls.size)
    }
    check("cache: other clients and copies share it") {
        val url = "$base/count/$tag-fresh?cc=max-age%3D3600"
        listOf(client.fetch(url).summary(), client.newBuilder().build().fetch(url).summary())
    }
    check("cache: cache(null)") {
        client.newBuilder().cache(null).build().fetch("$base/count/$tag-fresh?cc=max-age%3D3600").summary()
    }
    check("cache: no header is revalidated or refetched") {
        val url = "$base/count/$tag-plain"
        listOf(client.fetch(url).text(), client.fetch(url).text())
    }
    check("cache: no-store") {
        val url = "$base/count/$tag-nostore?cc=no-store,max-age%3D3600"
        listOf(client.fetch(url).summary(), client.fetch(url).summary())
    }
    check("cache: request no-store") {
        val url = "$base/count/$tag-reqnostore?cc=max-age%3D3600"
        val noStore = CacheControl.Builder().noStore().build()
        listOf(client.fetch(url) { cacheControl(noStore) }.summary(), client.fetch(url).summary())
    }
    check("cache: no-cache revalidates") {
        val url = "$base/count/$tag-etag?cc=no-cache&etag=v1"
        listOf(client.fetch(url).summary(), client.fetch(url).summary(), client.fetch(url).summary())
    }
    check("cache: a 304 updates the headers") {
        val url = "$base/count/$tag-etag2?cc=no-cache&etag=v2"
        client.fetch(url).close()
        client.fetch(url).use { "${it.code} ${it.header("X-Count")} ${it.header("Content-Type")}" }
    }
    check("cache: changed etag") {
        val url = "$base/count/$tag-etag3?cc=no-cache&etag=changing"
        listOf(client.fetch(url).summary(), client.fetch(url).summary())
    }
    check("cache: request max-age=0") {
        val url = "$base/count/$tag-zero?cc=max-age%3D3600"
        client.fetch(url).close()
        client.fetch(url) { header("Cache-Control", "max-age=0") }.text()
    }
    check("cache: FORCE_NETWORK") {
        val url = "$base/count/$tag-force?cc=max-age%3D3600"
        listOf(client.fetch(url).text(), client.fetch(url) { cacheControl(CacheControl.FORCE_NETWORK) }.summary(), client.fetch(url).summary())
    }
    check("cache: FORCE_CACHE without an entry") {
        client.fetch("$base/count/$tag-none") { cacheControl(CacheControl.FORCE_CACHE) }.use { "${it.code} ${it.message} [${it.body.string()}]" }
    }
    check("cache: FORCE_CACHE takes a stale entry") {
        val url = "$base/count/$tag-stale?cc=max-age%3D0"
        client.fetch(url).text()
        client.fetch(url) { cacheControl(CacheControl.FORCE_CACHE) }.use { "${it.code} ${it.header("Warning")} ${it.body.string()}" }
    }
    check("cache: Vary") {
        val url = "$base/count/$tag-vary?cc=max-age%3D3600&vary=X-Lang"
        listOf("a", "a", "b", "b").map { lang -> client.fetch(url) { header("X-Lang", lang) }.text() }
    }
    check("cache: Vary *") {
        val url = "$base/count/$tag-star?cc=max-age%3D3600&vary=*"
        listOf(client.fetch(url).text(), client.fetch(url).text())
    }
    check("cache: a network interceptor decides") {
        val url = "$base/count/$tag-rewrite?cc=no-store"
        val c = client.newBuilder().addNetworkInterceptor(Rewrite("public, max-age=600")).build()
        listOf(c.fetch(url).summary(), c.fetch(url).summary())
    }
    check("cache: an application interceptor does not") {
        val url = "$base/count/$tag-apprewrite?cc=no-store"
        val c = client.newBuilder().addInterceptor(Rewrite("public, max-age=600")).build()
        listOf(c.fetch(url).summary(), c.fetch(url).summary())
    }
    check("cache: post is not stored and invalidates") {
        val url = "$base/count/$tag-post?cc=max-age%3D3600"
        listOf(client.fetch(url).text(), client.fetch(url) { post("x".toRequestBody()) }.text(), client.fetch(url).text())
    }
    check("cache: errors") {
        val url = "$base/count/$tag-error?cc=max-age%3D3600&status=500"
        listOf(client.fetch(url).summary(), client.fetch(url).summary())
    }
    check("cache: redirect target") {
        val to = "/count/$tag-target?cc=max-age%3D3600".replace("?", "%3F").replace("=", "%3D").replace("%3D3600", "%253D3600")
        val url = "$base/redirect?to=$to"
        listOf(client.fetch(url).summary(), client.fetch(url).summary())
    }
    check("cache: evictAll") {
        val url = "$base/count/$tag-evict?cc=max-age%3D3600"
        client.fetch(url).close()
        client.cache!!.evictAll()
        client.fetch(url).summary()
    }

    check("cookies: own jar") {
        val saved = mutableListOf<String>()
        val jar = object : CookieJar {
            override fun loadForRequest(url: HttpUrl) = listOf(
                Cookie.Builder().name("a").value("1").domain(url.host).build(),
                Cookie.Builder().name("b").value("2").domain(url.host).build(),
            )
            override fun saveFromResponse(url: HttpUrl, cookies: List<Cookie>) {
                saved += cookies.map { "${url.encodedPath} ${it.name}=${it.value}" }
            }
        }
        val seen = client.newBuilder().cookieJar(jar).build().fetch("$base/cookies?set=x%3D9&header=Cookie").text()
        "$seen $saved"
    }
    check("cookies: NO_COOKIES") {
        client.fetch("$base/cookies?set=kept%3D1&header=Cookie").close()
        client.newBuilder().cookieJar(CookieJar.NO_COOKIES).build().fetch("$base/cookies?header=Cookie").text()
    }
    check("cookies: parse") {
        val url = "https://www.example.com/a/b/c".toHttpUrl()
        listOf(
            "sid=1", " sid = 1 ; Path=/; Secure; HttpOnly", "a=b; Domain=.example.com; Path=/x", "a=b; domain=other.com",
            "a=b; domain=com", "novalue", "=x", "a=", "a=\"q\"", "a=b; Max-Age=0", "a=b; Path=relative",
            "a=b; Expires=Sun, 06 Nov 2094 08:49:37 GMT", "a=b; expires=Sunday, 06-Nov-94 08:49:37 GMT", "a=b; expires=junk",
        ).map { Cookie.parse(url, it)?.toString() }.joinToString("\n")
    }
    check("cookies: fields") {
        val c = Cookie.parse("https://www.example.com/a/b".toHttpUrl(), "n=v; Domain=example.com; Secure")!!
        "${c.name} ${c.value} ${c.domain} ${c.path} ${c.hostOnly} ${c.secure} ${c.httpOnly} ${c.persistent} ${c.expiresAt}"
    }
    check("cookies: matches") {
        val c = Cookie.parse("https://example.com/".toHttpUrl(), "n=v; Domain=example.com; Path=/a; Secure")!!
        listOf("https://example.com/a", "https://sub.example.com/a/b", "https://example.com/ab", "http://example.com/a", "https://notexample.com/a")
            .map { c.matches(it.toHttpUrl()) }
    }
    check("cookies: builder rejects") { Cookie.Builder().name(" a") }

    check("401 authenticator") {
        val auth = Authenticator { _, response ->
            if (response.request.header("Authorization") != null) null
            else response.request.newBuilder().header("Authorization", Credentials.basic("user", "pw")).build()
        }
        client.newBuilder().authenticator(auth).build().fetch("$base/auth").use { "${it.code} ${it.body.string()} ${it.priorResponse?.code}" }
    }
    check("401 without one") { client.fetch("$base/auth").use { it.code } }
    check("connection failure is an IOException") {
        try {
            client.fetch("$base/fail").close()
            "answered"
        } catch (e: IOException) {
            "IOException"
        }
    }

    check("form body") {
        val form = FormBody.Builder().add("a b", "c&d=e").add("中", "文+").addEncoded("x%20y", "1%2B2").build()
        "${form.contentLength()} ${form.contentType()} ${form.name(0)} ${client.fetch("$base/body") { post(form) }.text()}"
    }
    check("multipart body") {
        val body = MultipartBody.Builder("BOUNDARY").setType(MultipartBody.FORM)
            .addFormDataPart("name", "value \"quoted\"")
            .addFormDataPart("na\"me", "f.txt", "data".toRequestBody("text/plain".toMediaType()))
            .build()
        "${body.contentType()} ${client.fetch("$base/body") { post(body) }.text()}"
    }
    check("multipart without parts") { MultipartBody.Builder("B").build() }
    check("binary body") {
        val bytes = ByteArray(6) { (it * 50).toByte() }
        client.fetch("$base/body") { post(bytes.toRequestBody("application/x-bin".toMediaType())) }.text()
    }
    check("guest RequestBody") {
        val body = object : RequestBody() {
            override fun contentType(): MediaType = "text/custom".toMediaType()
            override fun writeTo(sink: BufferedSink) { sink.writeUtf8("written ").writeUtf8("by hand") }
        }
        client.fetch("$base/body") { put(body) }.text()
    }
    check("body media type wins") {
        client.fetch("$base/body") { header("Content-Type", "text/mine").post("x".toRequestBody("text/body".toMediaType())) }.text()
    }

    check("CacheControl text") {
        listOf(
            CacheControl.FORCE_CACHE, CacheControl.FORCE_NETWORK, CacheControl.Builder().build(),
            CacheControl.Builder().maxAge(10.minutes).build(),
            CacheControl.Builder().noCache().noStore().maxStale(5.seconds).minFresh(1.hours).onlyIfCached().noTransform().immutable().build(),
        ).joinToString("\n") { "[$it]" }
    }
    check("CacheControl parse") {
        listOf(
            headersOf("Cache-Control", "max-age=5, private, must-revalidate"),
            headersOf("cache-control", "MAX-AGE=\"7\"; s-maxage=9 , public"),
            headersOf("Cache-Control", "max-age=1", "Cache-Control", "no-store"),
            headersOf("Pragma", "no-cache"), headersOf("Cache-Control", "max-stale"), headersOf("Cache-Control", "max-age=99999999999, max-age=-3"),
        ).map { CacheControl.parse(it) }.joinToString("\n") {
            "$it|${it.noCache}|${it.noStore}|${it.maxAgeSeconds}|${it.sMaxAgeSeconds}|${it.isPrivate}|${it.isPublic}|${it.mustRevalidate}|${it.maxStaleSeconds}"
        }
    }
    check("Request.cacheControl replaces") {
        val r = Request.Builder().url(base).header("Cache-Control", "no-store").cacheControl(CacheControl.FORCE_NETWORK).build()
        val s = r.newBuilder().cacheControl(CacheControl.Builder().build()).build()
        "${r.headers.values("Cache-Control")} ${s.headers.values("Cache-Control")}"
    }

    check("Headers") {
        val h = Headers.Builder().add("B", "1").add("a", "2").add("b", " 3 ").set("A", "4").build()
        "$h|${h.names()}|${h["b"]}|${h.values("B")}|${h.toMultimap()}|${h.size}|${h.toList()}"
    }
    check("Headers.getDate") { headersOf("Date", "Sun, 06 Nov 1994 08:49:37 GMT").getDate("date")?.time }
    check("Headers builder rejects") { Headers.Builder().add("bad name", "x") }
    check("MediaType") {
        listOf("text/html; charset=GBK", "image/png", "bad", "text/plain; charset=nope; q=\"x y\"").joinToString("\n") { s ->
            s.toMediaTypeOrNull().let { "$it|${it?.type}|${it?.subtype}|${it?.charset()}" }
        }
    }
    check("Response headers") {
        client.fetch("$base/headers").use { "${it.header("x-multi")} ${it.headers("X-Multi")} ${it.header("none", "d")} ${it.headers["X-One"]}" }
    }
    check("Response charset") { client.fetch("$base/gbk").text() }
    check("peekBody leaves the body") { client.fetch("$base/echo?peek").use { "${it.peekBody(4).string()} ${it.body.string()}" } }
    check("Request defaults") {
        val r = Request.Builder().url("$base/x").build()
        "${r.method} ${r.body} ${r.headers.size} ${r.newBuilder().post("a".toRequestBody()).build().method}"
    }
    check("post needs a body") { Request.Builder().url(base).method("POST", null) }
    check("get rejects a body") { Request.Builder().url(base).method("GET", "x".toRequestBody()) }
    check("Request without url") { Request.Builder().build() }
}

fun Group.urls(env: Env) {
    check("parse") {
        listOf(
            "HTTP://Example.COM:80/a/../b/./c", "https://example.com", "https://example.com:8443/?", "https://u:p@example.com/",
            "https://example.com/a b?q=a b&c=中#f r", "https://example.com/%E4%B8%AD?x=%zz", "https://例子.com/", "https://[::1]:8080/x",
            "ftp://example.com", "example.com", "https://", "https://exa mple.com", " https://example.com/trim ", "https://example.com/a//b/",
            "https://example.com/?a=1&&b", "https:\\\\example.com\\x", "https://example.com/;p=1/x'y\"z",
        ).joinToString("\n") { it.toHttpUrlOrNull().toString() }
    }
    check("parts") {
        val u = "https://us%40er:p%3Aw@a.b.example.co.uk:444/x%2Fy/z/?a=1&b=%26&a=2&e&f=#fr%20ag".toHttpUrl()
        listOf(
            u.scheme, u.host, u.port, u.pathSegments, u.encodedPathSegments, u.encodedPath, u.pathSize, u.query,
            u.encodedQuery, u.fragment, u.encodedFragment, u.queryParameterNames, u.queryParameterValues("a"), u.queryParameter("b"),
            u.queryParameter("e"), u.queryParameter("f"), u.queryParameter("none"), u.isHttps,
        ).joinToString("|")
    }
    check("topPrivateDomain") {
        listOf("a.b.example.co.uk", "example.com", "com", "x.github.io", "a.com.tw", "1.2.3.4").map { "https://$it/".toHttpUrl().topPrivateDomain() }
    }
    check("resolve") {
        val u = "https://example.com/a/b/c?q#f".toHttpUrl()
        listOf("d", "../d", "/d", "//other.com/x", "?z", "#g", "", "https://x.y/", "./", "javascript:1", "d e").map { u.resolve(it).toString() }
    }
    check("builder query") {
        "https://e.com/p?a=1&b=2".toHttpUrl().newBuilder()
            .addQueryParameter("sp ace", "a+b&c=d/é'\"<>[]").addEncodedQueryParameter("enc", "x%20y+z")
            .setQueryParameter("a", "9").removeAllQueryParameters("b").addQueryParameter("nul", null).build()
    }
    check("builder path") {
        "https://e.com/one/two/".toHttpUrl().newBuilder()
            .addPathSegment("a/b c%20").addPathSegments("x/y z/").addEncodedPathSegment("p%2Fq").setPathSegment(0, "ONE").removePathSegment(1).build()
    }
    check("builder from nothing") {
        HttpUrl.Builder().scheme("https").host("e.com").port(8080).addPathSegment("x").query("a=b c&d").fragment("f f").build()
    }
    check("builder newBuilder(link)") { "https://e.com/a/b".toHttpUrl().newBuilder("../c?d")?.build() }
    check("builder username") { "https://e.com/".toHttpUrl().newBuilder().username("a@b").password("c:d").build() }
    check("builder without host") { HttpUrl.Builder().scheme("https").build() }
    check("encodedPath rejects") { "https://e.com/".toHttpUrl().newBuilder().encodedPath("x") }
    check("equality") { "https://e.com:443/a".toHttpUrl() == "HTTPS://E.com/a".toHttpUrl() }
    check("hash in a set") { setOf("https://e.com/a".toHttpUrl(), "https://e.com/a".toHttpUrl()).size }
    check("toUri and toUrl") { "https://e.com/a?b=[c]|d#e".toHttpUrl().let { "${it.toUri()} ${it.toUrl()}" } }
    check("java.net.URL") {
        val u = java.net.URL("https://u@e.com:81/a/b.html?q=1#r")
        "${u.host}|${u.path}|$u"
    }
    check("java.net.URI") {
        val u = java.net.URI("https://e.com/a/b%20c?q=1%26#r")
        "${u.host}|${u.path}|${u.query}|${u.fragment}|$u"
    }
    check("java.net.URI rejects") { java.net.URI("https://e.com/a b") }
    check("URLEncoder") { java.net.URLEncoder.encode("a b+c/中~*'()", "UTF-8") }
    check("URLDecoder") { java.net.URLDecoder.decode("a+b%2Bc%E4%B8%AD", "UTF-8") }
}
