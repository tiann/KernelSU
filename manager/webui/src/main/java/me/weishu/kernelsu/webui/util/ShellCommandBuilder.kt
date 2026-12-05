package me.weishu.kernelsu.webui.util

import me.weishu.kernelsu.webui.platform.ExecOptions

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
        val builder = StringBuilder()
        appendOptions(builder, options)
        builder.append(command)
        return builder.toString()
    }

    fun buildSpawnCommand(command: String, args: List<String>, options: ExecOptions): String {
        val builder = StringBuilder()
        appendOptions(builder, options)
        builder.append(command)
        for (arg in args) {
            builder.append(' ').append(posixQuote(arg))
        }
        return builder.toString()
    }

    private fun appendOptions(builder: StringBuilder, options: ExecOptions) {
        val cwd = options.cwd
        if (!cwd.isNullOrEmpty()) {
            builder.append("cd ").append(posixQuote(cwd)).append(';')
        }
        for ((key, value) in options.env) {
            if (!ENV_NAME.matches(key)) continue
            builder.append("export ").append(key).append('=').append(posixQuote(value)).append(';')
        }
    }

    fun parseExecOptions(json: String?): ExecOptions {
        val root = Json.parse(json) ?: return ExecOptions()
        val cwd = root.stringField("cwd")?.takeIf { it.isNotEmpty() }
        val env = LinkedHashMap<String, String>()
        val envElement = root.field("env")
        for ((key, value) in (envElement as? JsonElement.Obj)?.fields.orEmpty()) {
            val stringValue = (value as? JsonElement.Str)?.value ?: continue
            env[key] = stringValue
        }
        return ExecOptions(cwd = cwd, env = env)
    }
}
