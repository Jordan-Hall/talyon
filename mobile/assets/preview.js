// Recovery is read-only: a missing receipt never proves a broker did not fill.
async function recoverPendingMutations() {
  const keys = [];
  for (let i = 0; i < sessionStorage.length; i += 1) {
    const key = sessionStorage.key(i);
    if (key?.startsWith("goldDeskPending:")) keys.push(key);
  }
  for (const key of keys) {
    const commandId = key.slice("goldDeskPending:".length);
    try {
      const existing = await api(`/api/v1/commands/${encodeURIComponent(commandId)}`);
      sessionStorage.removeItem(key);
      watchCommand(existing.command_id);
    } catch {
      showToast("An earlier command has no confirmed receipt. Check broker positions and Activity before repeating it.", true);
    }
  }
}
if (state.token) recoverPendingMutations();
