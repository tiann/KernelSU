package me.weishu.kernelsu.webui.util

import me.weishu.kernelsu.webui.platform.ExecOptions
import org.json.JSONObject

/**
 * Builds shell command strings with correct POSIX quoting.
 *
 * The exec command must keep the command itself raw so pipelines and redirections work, but every
 * option value and every spawn argument is quoted so a path or argument containing spaces or quotes
 * cannot break out of its position.
 */
internal object ShellCommandBuilder {
    private val ENV_NAME = Regex("[A-Za-z_][A-Za-z0-9_]*")

    /** Wraps [value] in single quotes, escaping embedded single quotes. */
    fun posixQuote(value: String): String {
        if (value.isEmpty()) return "''"
        return "'" + value.replace("'", "'\\''") + "'"
    }

    fun buildExecCommand(command: String, options: ExecOptions): String {
        requireNoNul(command, "command")
        val builder = StringBuilder()
        appendOptions(builder, options)
        builder.append(command)
        return builder.toString()
    }

    fun buildSpawnCommand(command: String, args: List<String>, options: ExecOptions): String {
        requireNoNul(command, "command")
        val builder = StringBuilder()
        appendOptions(builder, options)
        builder.append(command)
        for (arg in args) {
            requireNoNul(arg, "arg")
            builder.append(' ').append(posixQuote(arg))
        }
        return builder.toString()
    }

    private fun appendOptions(builder: StringBuilder, options: ExecOptions) {
        val cwd = options.cwd
        if (!cwd.isNullOrEmpty()) {
            requireNoNul(cwd, "cwd")
            builder.append("cd ").append(posixQuote(cwd)).append(" && ")
        }
        for ((key, value) in options.env) {
            if (!ENV_NAME.matches(key)) continue
            requireNoNul(value, "env[$key]")
            builder.append("export ").append(key).append('=').append(posixQuote(value)).append(';')
        }
    }

    private fun requireNoNul(value: String, label: String) {
        require('\u0000' !in value) { "$label must not contain NUL byte" }
    }

    fun parseExecOptions(json: String?): ExecOptions {
        if (json.isNullOrBlank()) return ExecOptions()
        val root = runCatching { JSONObject(json) }.getOrNull() ?: return ExecOptions()
        val cwd = (root.opt("cwd") as? String)?.takeIf { it.isNotEmpty() }
        val env = LinkedHashMap<String, String>()
        val envObj = root.optJSONObject("env")
        if (envObj != null) {
            val keys = envObj.keys()
            while (keys.hasNext()) {
                val key = keys.next()
                val stringValue = envObj.opt(key) as? String ?: continue
                env[key] = stringValue
            }
        }
        return ExecOptions(cwd = cwd, env = env)
    }
}
