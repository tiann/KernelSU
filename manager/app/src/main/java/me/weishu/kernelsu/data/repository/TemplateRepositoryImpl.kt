package me.weishu.kernelsu.data.repository

import android.util.Log
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import me.weishu.kernelsu.data.model.TemplateInfo
import me.weishu.kernelsu.ksuApp
import me.weishu.kernelsu.ui.util.getAppProfileTemplate
import me.weishu.kernelsu.ui.util.listAppProfileTemplates
import me.weishu.kernelsu.ui.util.readBody
import me.weishu.kernelsu.ui.util.readJson
import me.weishu.kernelsu.ui.util.setAppProfileTemplate
import okhttp3.Request
import org.json.JSONArray
import org.json.JSONObject

class TemplateRepositoryImpl : TemplateRepository {

    companion object {
        private const val TAG = "TemplateRepository"
        private const val TEMPLATE_INDEX_URL = "https://kernelsu.org/templates/index.json"
        private const val TEMPLATE_URL = "https://kernelsu.org/templates/%s"
    }

    override suspend fun getTemplates(sync: Boolean): Result<List<TemplateInfo>> = withContext(Dispatchers.IO) {
        runCatching {
            val localTemplateIds = listAppProfileTemplates()
            Log.i(TAG, "localTemplateIds: $localTemplateIds")
            if (localTemplateIds.isEmpty() || sync) {
                fetchRemoteTemplates()
            }
            listAppProfileTemplates().mapNotNull { getTemplateInfoById(it) }
        }.onFailure { if (it is CancellationException) throw it }
    }

    override suspend fun importTemplates(jsonString: String): Result<Unit> = withContext(Dispatchers.IO) {
        runCatching {
            val array = try {
                JSONArray(jsonString)
            } catch (e: Exception) {
                try {
                    val json = JSONObject(jsonString)
                    JSONArray().apply { put(json) }
                } catch (e: Exception) {
                    throw Exception("invalid templates: $jsonString")
                }
            }

            (0 until array.length()).forEach { i ->
                runCatching {
                    val template = array.getJSONObject(i)
                    val id = template.getString("id")
                    template.put("local", true)
                    setAppProfileTemplate(id, template.toString())
                }.onFailure { e ->
                    Log.e(TAG, "ignore invalid template: $array", e)
                }
            }
        }
    }

    override suspend fun exportTemplates(): Result<String> = withContext(Dispatchers.IO) {
        runCatching {
            val templates = listAppProfileTemplates()
                .mapNotNull { getTemplateInfoById(it) }
                .filter { it.local }
            if (templates.isEmpty()) {
                throw Exception("No templates to export")
            }
            JSONArray(templates.map { it.toJSON() }).toString()
        }
    }

    override suspend fun getTemplate(id: String): Result<TemplateInfo> = withContext(Dispatchers.IO) {
        runCatching {
            getTemplateInfoById(id) ?: throw Exception("Template not found: $id")
        }
    }

    private suspend fun fetchRemoteTemplates() {
        runCatching {
            val remoteTemplateIds = ksuApp.okhttpClient.newCall(
                Request.Builder().url(TEMPLATE_INDEX_URL).build()
            ).readBody { JSONArray(it.string()) }
            Log.i(TAG, "fetchRemoteTemplates: $remoteTemplateIds")
            for (i in 0 until remoteTemplateIds.length()) {
                val id = remoteTemplateIds.getString(i)
                Log.i(TAG, "fetch template: $id")
                runCatching {
                    val json = ksuApp.okhttpClient.newCall(
                        Request.Builder().url(TEMPLATE_URL.format(id)).build()
                    ).readJson()
                    if (TemplateInfo.fromJSON(json) != null) {
                        json.put("local", false)
                        setAppProfileTemplate(id, json.toString())
                    }
                }.onFailure {
                    if (it is CancellationException) throw it
                    Log.e(TAG, "ignore unavailable or invalid template: $id", it)
                }
            }
        }.onFailure {
            if (it is CancellationException) throw it
            Log.e(TAG, "fetchRemoteTemplates: $it", it)
        }
    }

    private fun getTemplateInfoById(id: String): TemplateInfo? {
        return runCatching {
            TemplateInfo.fromJSON(JSONObject(getAppProfileTemplate(id)))
        }.onFailure {
            Log.e(TAG, "ignore invalid template: $it", it)
        }.getOrNull()
    }
}
