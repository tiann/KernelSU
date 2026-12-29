package me.weishu.kernelsu.data.repository

import me.weishu.kernelsu.data.model.AppInfo
import me.weishu.kernelsu.data.model.AppList

interface SuperUserRepository {
    suspend fun getAppList(): Result<AppList>
    suspend fun refreshProfiles(currentApps: List<AppInfo>): Result<List<AppInfo>>
}
