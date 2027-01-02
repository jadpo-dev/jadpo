package dev.jadpo.app

import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.launch

/** What there is one of, whether the app is open or only sending what waited. */
class Shared private constructor(app: Context) {
    val keeps = Kept(app)
    val site = Site(BuildConfig.SITE, keeps) {
        val all = app.resources.configuration.locales
        (0 until all.size()).joinToString { at ->
            all[at].toLanguageTag() + if (at == 0) "" else ";q=0.${(10 - at).coerceAtLeast(1)}"
        }
    }
    val waiting = Waiting(site, keeps, Dispatchers.IO) { SendService.arrange(app) }

    companion object {
        private var made: Shared? = null

        /** Asked for on the main thread alone. */
        fun of(context: Context): Shared = made ?: Shared(context.applicationContext).also { made = it }
    }
}

/** Sends what waited for a connection, which the phone starts when there is one. */
class SendService : JobService() {
    private val scope: CoroutineScope = MainScope()
    private var work: Job? = null

    override fun onStartJob(params: JobParameters): Boolean {
        work = scope.launch {
            val all = Shared.of(this@SendService).waiting.flush()
            jobFinished(params, !all)
        }
        return true
    }

    override fun onStopJob(params: JobParameters): Boolean {
        work?.cancel()
        return true
    }

    companion object {
        fun arrange(context: Context) {
            val job = JobInfo.Builder(1, ComponentName(context, SendService::class.java))
                .setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY)
                .build()
            context.getSystemService(JobScheduler::class.java).schedule(job)
        }
    }
}
