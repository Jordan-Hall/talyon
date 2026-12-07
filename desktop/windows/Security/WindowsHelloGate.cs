using System;
using System.Threading.Tasks;
using Windows.Security.Credentials;
using Windows.Security.Credentials.UI;

namespace Kedge.Desktop.Windows.Security;

/// <summary>
/// True native Windows security integration:
/// - Windows Hello biometric verification before arming live trade execution.
/// - Windows Credential Vault for broker tokens and Hub session secrets.
/// </summary>
internal static class WindowsHelloGate
{
    private const string VaultResource = "KedgeDesktop.BrokerSecrets";

    internal static async Task<(bool Verified, string Message)> VerifyBiometricForArmAsync()
    {
        var availability = await UserConsentVerifier.CheckAvailabilityAsync();
        if (availability != UserConsentVerifierAvailability.Available)
        {
            return (false, $"Windows Hello unavailable ({availability}). Configure Windows Hello PIN or biometrics in Windows Settings to arm live trading.");
        }

        var result = await UserConsentVerifier.RequestVerificationAsync(
            $"Confirm your identity to arm live order execution in {Kedge.Desktop.Windows.Services.DesktopSession.Brand.Name}.");

        return result == UserConsentVerificationResult.Verified
            ? (true, "Verified via Windows Hello")
            : (false, $"Verification cancelled or failed ({result})");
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
