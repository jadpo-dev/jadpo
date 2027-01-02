package dev.jadpo.app

import android.app.Activity
import android.os.Build
import androidx.credentials.CredentialManager
import androidx.credentials.GetCredentialRequest
import androidx.credentials.GetPublicKeyCredentialOption
import androidx.credentials.PublicKeyCredential
import androidx.credentials.exceptions.GetCredentialCancellationException
import androidx.credentials.exceptions.GetCredentialException

/** Whether this phone can do what a button `needs`, which a newer server may name something else in. */
fun phoneHas(needs: String): Boolean = needs == "passkey" && Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE

/**
 * Has the phone show the passkeys someone has for the site, as `asks` says, and
 * tells `then` of the one they chose: `null` when there is none to give, and
 * nothing when they closed what it showed.
 */
suspend fun askForPasskey(activity: Activity, asks: String, then: (String?) -> Unit) {
    val request = GetCredentialRequest(listOf(GetPublicKeyCredentialOption(asks)))
    val chosen = try {
        CredentialManager.create(activity).getCredential(activity, request).credential as? PublicKeyCredential
    } catch (_: GetCredentialCancellationException) {
        return
    } catch (_: GetCredentialException) {
        null
    }
    then(chosen?.authenticationResponseJson)
}
