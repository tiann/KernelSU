package me.weishu.kernelsu.ui.viewmodel

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import me.weishu.kernelsu.data.repository.SettingsRepository
import me.weishu.kernelsu.data.repository.SettingsRepositoryImpl
import me.weishu.kernelsu.ui.util.SulogEntry
import me.weishu.kernelsu.ui.util.SulogEventFilter
import me.weishu.kernelsu.ui.util.SulogFile
import me.weishu.kernelsu.ui.util.SulogFileCleanAction
import me.weishu.kernelsu.ui.util.buildVisibleSulogEntries
import me.weishu.kernelsu.ui.util.cleanSulogFile
import me.weishu.kernelsu.ui.util.defaultSulogEventFilters
import me.weishu.kernelsu.ui.util.deleteSulogFile
import me.weishu.kernelsu.ui.util.listSulogFiles
import me.weishu.kernelsu.ui.util.parseSulogLines
import me.weishu.kernelsu.ui.util.readSulogFile
import me.weishu.kernelsu.ui.util.resolveSulogFileCleanAction

data class SulogUiState(
    val isLoading: Boolean = true,
    val isRefreshing: Boolean = false,
    val sulogStatus: String = "",
    val isSulogEnabled: Boolean = false,
    val searchText: String = "",
    val selectedFilters: Set<SulogEventFilter> = defaultSulogEventFilters(),
    val files: List<SulogFile> = emptyList(),
    val selectedFilePath: String? = null,
    val browseEntries: List<SulogEntry> = emptyList(),
    val visibleEntries: List<SulogEntry> = emptyList(),
    val errorMessage: String? = null,
)

class SulogViewModel(
    private val repo: SettingsRepository = SettingsRepositoryImpl(),
) : ViewModel() {
    private val _uiState = MutableStateFlow(SulogUiState())
    val uiState: StateFlow<SulogUiState> = _uiState.asStateFlow()
    private val entriesFlow = MutableStateFlow<List<SulogEntry>>(emptyList())
    private val searchTextFlow = MutableStateFlow("")
    private val selectedFiltersFlow = MutableStateFlow(defaultSulogEventFilters())

    private var refreshJob: Job? = null

    init {
        val savedFilters = repo.suLogFilters
            ?.mapNotNull { raw -> SulogEventFilter.entries.firstOrNull { it.name == raw } }
            ?.toSet()
            ?.ifEmpty { defaultSulogEventFilters() }
            ?: defaultSulogEventFilters()
        selectedFiltersFlow.value = savedFilters
        _uiState.update { it.copy(selectedFilters = savedFilters) }

        viewModelScope.launch(Dispatchers.Default) {
            val browseEntries = combine(entriesFlow, selectedFiltersFlow) { entries, selectedFilters ->
                buildVisibleSulogEntries(entries, "", selectedFilters)
            }
            combine(browseEntries, searchTextFlow) { entries, searchText ->
                val query = searchText.trim().lowercase()
                val matches = if (query.isEmpty()) entries else entries.filter { query in it.searchableText }
                entries to matches
            }.collect { (entries, matches) ->
                _uiState.update { it.copy(browseEntries = entries, visibleEntries = matches) }
            }
        }
    }

    fun refresh(preferredFilePath: String? = _uiState.value.selectedFilePath) {
        refreshJob?.cancel()
        refreshJob = viewModelScope.launch(Dispatchers.IO) {
            _uiState.update { it.copy(isLoading = true, errorMessage = null) }
            runCatching {
                val sulogStatus = repo.getSulogStatus()
                val isSulogEnabled = if (sulogStatus == "forced") {
                    repo.getSulogValue() == 1L
                } else {
                    repo.getSulogPersistValue() == 1L
                }
                val files = listSulogFiles()
                currentCoroutineContext().ensureActive()
                val selectedFile = when {
                    files.isEmpty() -> null
                    preferredFilePath != null -> files.firstOrNull { it.path == preferredFilePath } ?: files.first()
                    else -> files.first()
                }
                val logLines = selectedFile?.let { readSulogFile(it.path) }.orEmpty()
                val entries = parseSulogLines(
                    lines = logLines,
                    fileName = selectedFile?.name,
                    fileLastModifiedMillis = selectedFile?.lastModifiedMillis ?: -1L,
                )
                currentCoroutineContext().ensureActive()
                _uiState.update { current ->
                    current.copy(
                        isLoading = false,
                        sulogStatus = sulogStatus,
                        isSulogEnabled = isSulogEnabled,
                        files = files,
                        selectedFilePath = selectedFile?.path,
                    )
                }
                entriesFlow.value = entries
            }.onFailure { error ->
                if (error is kotlinx.coroutines.CancellationException) {
                    throw error
                }
                _uiState.update {
                    it.copy(
                        isLoading = false,
                        errorMessage = error.message,
                    )
                }
            }
        }
    }

    fun refreshLatest() {
        refresh(preferredFilePath = null)
    }

    fun enableSulog() {
        val preferredFilePath = _uiState.value.selectedFilePath
        viewModelScope.launch(Dispatchers.IO) {
            _uiState.update { it.copy(isLoading = true, errorMessage = null) }
            if (repo.setSulogEnabled(true)) {
                repo.execKsudFeatureSave()
            }
            refresh(preferredFilePath)
        }
    }

    fun cleanFile() {
        val currentState = _uiState.value
        val path = currentState.selectedFilePath ?: return
        val cleanAction = resolveSulogFileCleanAction(currentState.files, path)
        viewModelScope.launch(Dispatchers.IO) {
            when (cleanAction) {
                SulogFileCleanAction.Clear -> cleanSulogFile(path)
                SulogFileCleanAction.Delete -> deleteSulogFile(path)
            }
            refresh(path)
        }
    }

    fun setSearchText(searchText: String) {
        searchTextFlow.value = searchText
        _uiState.update { currentState ->
            currentState.copy(
                searchText = searchText,
            )
        }
    }

    fun toggleFilter(filter: SulogEventFilter) {
        _uiState.update { currentState ->
            val selectedFilters = currentState.selectedFilters.toMutableSet().apply {
                if (!add(filter)) remove(filter)
            }
            selectedFiltersFlow.value = selectedFilters
            repo.suLogFilters = selectedFilters.map { it.name }.toSet()
            currentState.copy(
                selectedFilters = selectedFilters,
            )
        }
    }
}
