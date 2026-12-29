package parity

import eu.kanade.tachiyomi.source.model.MangasPage
import eu.kanade.tachiyomi.source.online.HttpSource
import okhttp3.Cache
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import java.io.File

/** On the JVM: every group against the real libraries. */
fun main(args: Array<String>) {
    val dir = File.createTempFile("parity", "").apply { delete() }
    try {
        val env = Env(args[0], OkHttpClient.Builder().cache(Cache(File(dir, "cache"), 8L shl 20)).build())
        for ((name, _) in groups) runGroup(name, 0, env) { println("$name\t$it") }
    } finally {
        dir.deleteRecursively()
    }
}

/** In the VM: `popular(page)` runs group `page / 1000` from check `page % 1000`. */
class ParitySource : HttpSource() {
    override fun getName() = "Parity"
    override fun getLang() = "en"
    override fun getBaseUrl() = "http://parity.test"
    override fun getId() = 78L
    override fun getSupportsLatest() = false

    override fun popularMangaRequest(page: Int): Request {
        val env = Env(baseUrl, network.client)
        val name = groups[page / 1000].first
        runGroup(name, page % 1000, env) { post(env, "/__line", "$name\t$it") }
        return Request.Builder().url("$baseUrl/__done").build()
    }

    override fun popularMangaParse(response: Response) = MangasPage(ArrayList(), false)
}
