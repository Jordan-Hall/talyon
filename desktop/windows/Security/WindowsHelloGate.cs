using System;
using System.Threading.Tasks;
using Windows.Security.Credentials;
using Windows.Security.Credentials.UI;

namespace Kedge.Desktop.Windows.Security;

/// <summary>
/// True native Windows security integration:
/// - Windows Hello before a broker's account is armed, on a PC that has it set up.
/// - Windows Credential Vault for broker tokens and Hub session secrets.
/// </summary>
internal static class WindowsHelloGate
{
    private const string VaultResource = "KedgeDesktop.BrokerSecrets";

    /// <summary>
    /// Asks Windows Hello who is there (face, finger or PIN). Null when this PC
    /// has none set up, so nobody is locked out of their own account by that.
    /// </summary>
    internal static async Task<bool?> ConfirmAsync(nint window, string message)
    {
        try
        {
            if (await UserConsentVerifier.CheckAvailabilityAsync() != UserConsentVerifierAvailability.Available) return null;
        }
        catch (Exception) { return null; }
        // Set up, so from here only a yes is a yes. A desktop app must name the window it asks over.
        try { return await UserConsentVerifierInterop.RequestVerificationForWindowAsync(window, message) == UserConsentVerificationResult.Verified; }
        catch (Exception) { return false; }
    }

    internal static void SaveSecret(string key, string value)
    {
        var vault = new PasswordVault();
        try
        {
            var existing = vault.Retrieve(VaultResource, key);
            vault.Remove(existing);
        }
        catch
        {
            // Secret did not exist yet
        }
        vault.Add(new PasswordCredential(VaultResource, key, value));
    }

    internal static string? ReadSecret(string key)
    {
        try
        {
            var vault = new PasswordVault();
            var cred = vault.Retrieve(VaultResource, key);
            cred.RetrievePassword();
            return cred.Password;
        }
        catch
        {
            return null;
        }
    }
}
