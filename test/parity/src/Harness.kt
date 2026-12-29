package parity

import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody

/**
 * One group of checks. Every check is reported as it finishes, so that when the
 * VM aborts in one of them the runner knows which, and resumes behind it.
 */
class Group(private val skip: Int, private val report: (String) -> Unit) {
    private var index = 0

    fun check(label: String, block: () -> Any?) {
        val current = index++
        if (current < skip) return
        report("$current\t?\t$label")
        val outcome = try {
            "=\t$label\t${show(block())}"
        } catch (e: Throwable) {
            "!\t$label\t${e.javaClass.name}"
        }
        report("$current\t$outcome")
    }

    private fun show(value: Any?): String = when (value) {
        is ByteArray -> value.joinToString("") { "%02x".format(it) }
        is IntArray -> value.toList().toString()
        is Array<*> -> value.toList().toString()
        else -> value.toString()
    }.replace("\\", "\\\\").replace("\n", "\\n").replace("\r", "\\r").replace("\t", "\\t")
}

val groups: List<Pair<String, Group.(Env) -> Unit>> = listOf(
    "okhttp" to Group::okhttp,
    "urls" to Group::urls,
    "json" to Group::json,
    "html" to Group::html,
    "stdlib" to Group::stdlib,
    "coroutines" to Group::coroutines,
    "platform" to Group::platform,
)

class Env(val base: String, val client: OkHttpClient)

fun runGroup(name: String, skip: Int, env: Env, report: (String) -> Unit) {
    val body = groups.first { it.first == name }.second
    Group(skip) { report(it.replace(env.base, "BASE")) }.body(env)
}

fun post(env: Env, path: String, text: String) {
    env.client.newCall(Request.Builder().url(env.base + path).post(text.toRequestBody()).build()).execute().close()
}
