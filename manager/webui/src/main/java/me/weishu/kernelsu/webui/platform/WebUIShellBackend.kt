package me.weishu.kernelsu.webui.platform

import android.util.Log
import com.topjohnwu.superuser.CallbackList
import com.topjohnwu.superuser.Shell
import com.topjohnwu.superuser.ShellUtils
import com.topjohnwu.superuser.internal.UiThreadHandler
import me.weishu.kernelsu.webui.util.ShellCommandBuilder
import java.io.Closeable
import java.io.IOException
import java.util.concurrent.CompletableFuture
import java.util.concurrent.atomic.AtomicBoolean

/** Options shared by [WebUIShellBackend.exec] and [WebUIShellBackend.spawn]. */
data class ExecOptions(
    val cwd: String? = null,
    val env: Map<String, String> = emptyMap(),
)

/** The outcome of a synchronous shell command. */
data class ExecResult(
    val exitCode: Int,
    val stdout: String,
    val stderr: String,
)

/**
 * The seam between the WebUI bridge and whatever can run root shell commands.
 *
 * The library ships [LibsuShellBackend] as the working default, but a host can substitute its own
 * implementation (for example, a fake one in tests or a policy-checked one in production).
 */
interface WebUIShellBackend {
    fun execSync(command: String): String

    fun exec(command: String, options: ExecOptions = ExecOptions()): ExecResult

    /**
     * Spawns a command and streams its output.
     *
     * When the process exits with a non-zero code, [onError] must be called before [onExit],
     * because the WebUI library removes its spawn callback on the `exit` event.
     */
    fun spawn(
        command: String,
        args: List<String>,
        options: ExecOptions = ExecOptions(),
        onStdout: (String) -> Unit,
        onStderr: (String) -> Unit,
        onExit: (Int) -> Unit,
        onError: (Int, String) -> Unit,
    ): Closeable

    fun openManagedShell(globalMnt: Boolean = true): Shell
}

/** Creates a root shell, preferring the mount-master flag and degrading gracefully. */
fun defaultCreateRootShell(globalMnt: Boolean): Shell {
    val flags = if (globalMnt) Shell.FLAG_MOUNT_MASTER else 0
    return runCatching {
        Shell.Builder.create().setFlags(flags).build()
    }.getOrElse {
        runCatching {
            if (globalMnt) {
                Shell.Builder.create().setFlags(flags).build("su", "-mm")
            } else {
                Shell.Builder.create().setFlags(flags).build("su")
            }
        }.getOrElse { Shell.Builder.create().build("sh") }
    }
}

private const val TAG = "WebUIShellBackend"

/** Runs commands through libsu, one managed [Shell] per operation. */
class LibsuShellBackend(
    private val shellFactory: (globalMnt: Boolean) -> Shell = ::defaultCreateRootShell,
) : WebUIShellBackend {

    override fun execSync(command: String): String {
        val shell = shellFactory(true)
        return try {
            ShellUtils.fastCmd(shell, command)
        } finally {
            closeShellSafely(shell)
        }
    }

    override fun exec(command: String, options: ExecOptions): ExecResult {
        val finalCommand = ShellCommandBuilder.buildExecCommand(command, options)
        val shell = shellFactory(true)
        return try {
            val result = shell.newJob()
                .add(finalCommand)
                .to(ArrayList(), ArrayList())
                .exec()
            ExecResult(
                exitCode = result.code,
                stdout = result.out.joinToString(separator = "\n"),
                stderr = result.err.joinToString(separator = "\n"),
            )
        } finally {
            closeShellSafely(shell)
        }
    }

    override fun spawn(
        command: String,
        args: List<String>,
        options: ExecOptions,
        onStdout: (String) -> Unit,
        onStderr: (String) -> Unit,
        onExit: (Int) -> Unit,
        onError: (Int, String) -> Unit,
    ): Closeable {
        val finalCommand = ShellCommandBuilder.buildSpawnCommand(command, args, options)
        val shell = shellFactory(true)
        val closed = AtomicBoolean(false)
        val closeShell = {
            if (closed.compareAndSet(false, true)) {
                closeShellSafely(shell)
            }
        }

        val stdout = object : CallbackList<String>(UiThreadHandler::runAndWait) {
            override fun onAddElement(s: String) {
                onStdout(s)
            }
        }
        val stderr = object : CallbackList<String>(UiThreadHandler::runAndWait) {
            override fun onAddElement(s: String) {
                onStderr(s)
            }
        }

        val future = shell.newJob().add(finalCommand).to(stdout, stderr).enqueue()
        CompletableFuture.supplyAsync { future.get() }
            .thenAccept { result ->
                // The WebUI library removes the spawn callback on 'exit'; emit 'error' first.
                if (result.code != 0) {
                    onError(result.code, result.err.joinToString(separator = "\n"))
                }
                onExit(result.code)
            }
            .whenComplete { _, _ -> closeShell() }

        return Closeable { closeShell() }
    }

    override fun openManagedShell(globalMnt: Boolean): Shell = shellFactory(globalMnt)

    private fun closeShellSafely(shell: Shell) {
        try {
            shell.close()
        } catch (error: IOException) {
            Log.w(TAG, "Could not close WebUI shell", error)
        }
    }
}
