# Discord Assets

This directory contains the backup of the visual assets used by **agent-presence** on Discord Rich Presence and GitHub.

- `app-icon.png` (`1024x1024`): Main Discord Application icon (upload under **General Information**).
- `social-preview.png` (`1280x640`): GitHub repository social preview banner (**Settings → General → Social preview**).
- `art-assets/*.png` (`512x512`): Rich Presence asset images (upload all at once under **Rich Presence → Art Assets → Add Image(s)**; Discord uses each filename without `.png` as its asset key).

## Self-Hosting a Custom Discord Application

If you fork this repository and create your own Discord Application in the [Discord Developer Portal](https://discord.com/developers/applications):

1. Upload `app-icon.png` in **General Information**.
2. Upload all files inside `art-assets/` in **Rich Presence → Art Assets**.
3. Set `DEFAULT_CLIENT_ID` in `src/config/mod.rs` (or run `agent-presence config set-client-id <YOUR_ID>`).

## Attribution

- Most agent brand icons are sourced from [`@lobehub/icons`](https://github.com/lobehub/lobe-icons) (MIT License) and composited onto a unified `#141518` dark rounded card for consistent appearance on Discord.
- Custom marks (`aider.png`, `pi.png`, `status-working.png`, `status-idle.png`, `app-icon.png`) were created for this project under the MIT License.
- All third-party product names, logos, and trademarks belong to their respective owners.
