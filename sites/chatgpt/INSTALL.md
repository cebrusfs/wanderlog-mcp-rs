# Wanderlog Integration · ChatGPT 私人 Site

[English instructions](#english)

需要有 ChatGPT Sites、私人部署與 MCP 權限的帳號。這是非官方整合，請只連接自己的帳號。
使用預編譯的 `-chatgpt-site.zip` 免裝 Rust 和 Bun。每人各自部署一個私人 Site。
ZIP 本身不會建立 Site，也不會安裝桌面外掛。

## 第一次安裝

1. 從可信任的來源下載並核對 ZIP 的 SHA-256。將原始 ZIP 附在能使用 Sites 的對話中，貼上以下指示。不要附上 Cookie 或任何密鑰。

   > 請解開附件，用內附的 Worker 和 Wasm 建立全新的「Wanderlog Integration」Site，僅限本人存取。請保留隱藏目錄，依 INSTALL.md 的部署設定操作。只在新 Site 建立一次隨機密鑰，設為秘密且不要顯示。部署後請提供私人設定頁連結並檢查 MCP 工具清單。不要公開分享或發佈到目錄。

2. 確認 Site 屬於自己且僅限本人存取，再開啟它的 `/settings`。用電腦瀏覽器登入 Wanderlog，依「如何取得 Cookie？」說明，只將自己的 `connect.sid` 值貼到私人設定頁，按「驗證並加密儲存」。預設唯讀。
3. 若外掛尚未連線，至 **Plugins → Personal → Created by you** 安裝或連接這個 Site 的外掛。開新對話，請它執行 `connection_status`。有需要再到設定頁分別開啟編輯或建立行程。

**更新**時保留原 Site、資料庫和密鑰，只更新程式與結構遷移。更換 Cookie 會重設寫入權限。「移除連線」可刪除 Site 儲存的登入資料，若要撤銷登入請到 Wanderlog 登出。請勿轉傳已設定的資料夾。

## 部署設定 · Deployment contract

| Item | Required setting |
| --- | --- |
| Site | New owner-private ChatGPT Site per person. Keep the same project for upgrades. |
| Manifest | Copy `.openai/hosting.example.json` to `.openai/hosting.json` in the private project. Replace only the placeholder with the Site's own project ID. |
| Worker | Use `dist/server/index.js` and `dist/server/wanderlog_client_bg.wasm` as supplied. Keep both together. No static hosting or rebuild. |
| Database | Leave `d1` set to `DB`. Keep `drizzle/` at the project root so Sites applies the schema. |
| Secret | On first install generate 32 cryptographically random bytes, encode as standard base64 and store as the runtime secret `WANDERLOG_VAULT_KEY` before deployment. Never print it, commit it or put it in the manifest. |
| Plugin | Keep `mcp` in capabilities. Deploy privately through Sites. Use the plugin provisioned by Sites and verify `tools/list` at `/mcp` includes `connection_status`. |

## English

This unofficial integration requires an account with ChatGPT Sites, private deployment and MCP.
The prebuilt Site archive needs no Rust or Bun. Use a separate owner-private Site for each person.
The Worker trusts identity headers supplied by Sites. Never host it directly on a public endpoint.

1. Verify the SHA-256 of the trusted `-chatgpt-site.zip`. Attach the original archive to a Sites-enabled
   conversation. Ask Sites to extract it, including hidden files, and create an owner-private
   **Wanderlog Integration** Site using the deployment contract above. Ask for the private settings
   link and a check of MCP tool discovery. Keep credentials out of the conversation.
2. Confirm ownership and private access. Sign in to Wanderlog in a desktop browser. In Chrome open
   **Developer Tools → Application → Cookies → https://wanderlog.com**. Copy only your `connect.sid`
   value into your Site's `/settings` and select **驗證並加密儲存**. Access starts read-only.
3. If needed, open **Plugins → Personal → Created by you** and install or connect the Site's plugin.
   Start a new chat and call `connection_status`. Enable editing or creation separately only if needed.

For upgrades, keep the project, database and encryption key. Changing the key makes old sessions
unreadable. Replacing the cookie resets writes. **移除連線** removes the saved session. Sign out at
Wanderlog to revoke it. Never share a configured project. See `PRIVACY.md` in the archive.
