# MCP server

The hub speaks the Model Context Protocol at `POST /v1/mcp` (JSON-RPC 2.0, streamable HTTP). Any MCP client (Claude Desktop, Claude Code, Cursor, Codex and others) can connect with a hub access token.

```json
{
  "mcpServers": {
    "talyon": {
      "type": "http",
      "url": "https://<your-hub>/v1/mcp",
      "headers": { "Authorization": "Bearer <access token>" }
    }
  }
}
```

Each tool needs a token scope. A token only sees the tools its scopes allow (`tools/list` is filtered), and every call is checked again on the server.

**No tool places, changes or closes an order.** Two things do affect trading: with the `settings` scope, `set_strategy` and `set_channel` can switch a strategy or channel between off, alert and auto (auto lets the engine trade it), and `disarm` turns automatic trading off. Give an agent the `settings` scope only if you want it to do that.

| Tool | What it does | Scope | Writes |
|---|---|---|---|
| `list_accounts` | Accounts | `read` | no |
| `get_settings` | Account settings | `read` | no |
| `list_strategies` | Strategies | `read` | no |
| `list_channels` | Signal channels | `read` | no |
| `list_trades` | Trades | `read` | no |
| `trade_summary` | Results | `read` | no |
| `list_alerts` | Price alerts | `read` | no |
| `list_views` | Saved chart views | `read` | no |
| `set_strategy` | Change a strategy | `settings` | yes |
| `set_channel` | Change a channel | `settings` | yes |
| `update_settings` | Change account settings | `settings` | yes |
| `save_view` | Save a chart view | `views` | yes |
| `open_view` | Open a chart view | `views` | yes |
| `delete_view` | Delete a chart view | `views` | yes |
| `create_alert` | Add a price alert | `alerts` | yes |
| `update_alert` | Change a price alert | `alerts` | yes |
| `delete_alert` | Delete a price alert | `alerts` | yes |
| `disarm` | Disarm | `disarm` | yes |
| `get_quotes` | Live market quotes | `read` | no |
| `evaluate_formula` | Evaluate ratio or spread chart formula | `read` | no |
| `evaluate_script` | Run a TalyonScript indicator or strategy | `read` | no |
| `run_research_gate` | Evaluate candidate against the strict Research Gate | `read` | no |
| `list_research_lessons` | List failed-strategy research memory | `read` | no |
| `record_research_lesson` | Record a blocked strategy lesson | `settings` | yes |
