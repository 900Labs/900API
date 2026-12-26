# Install 900API

Download the latest stable release from [GitHub Releases](https://github.com/900Labs/900API/releases/latest). Open **Assets** and choose the package for your computer. The filenames and sizes below are examples from the published v0.4.0 release. Later releases can differ. Sizes use decimal MB.

| Your computer | v0.4.0 example | Size |
| --- | --- | --- |
| Mac with Apple silicon | `900API_0.4.0_aarch64.dmg` | 8.7 MB |
| Mac with Intel processor | `900API_0.4.0_x64.dmg` | 9.3 MB |
| Windows x64, connected | `900API_0.4.0_x64-setup.exe` | 6.2 MB |
| Windows x64, offline | `900API_0.4.0_x64-offline-setup.exe` | 305.2 MB |
| Windows x64, MSI | `900API_0.4.0_x64_en-US.msi` | 8.7 MB |
| Linux x86_64, AppImage | `900API_0.4.0_amd64.AppImage` | 87.1 MB |
| Linux x86_64, Debian package | `900API_0.4.0_amd64.deb` | 9.6 MB |
| Linux x86_64, RPM package | `900API-0.4.0-1.x86_64.rpm` | 9.6 MB |

On a Mac, choose **About This Mac** in the Apple menu to check the chip or processor. On Windows, check **Settings → System → About** for the system type. On Linux, `uname -m` shows the architecture. Choose the package that fits your distribution. The release page also includes Mac app archives.

## Limited or no internet

The small Windows setup may need to download Microsoft Edge WebView2 during installation. The larger offline setup includes WebView2. Download it once on a connected computer, along with `SHA256SUMS.txt`, and copy both to the target using a USB drive. The published v0.4.0 offline installer was tested on a fresh Windows Server 2022 machine with external internet blocked. Other systems may behave differently.

For other platforms, download the matching package and checksum file on a connected computer and copy them to the target. Installation prerequisites can vary by system.

## Check the download

Download `SHA256SUMS.txt` from the same official release page as the package. Compare the package's SHA-256 hash with its matching line in that file. For example, in a terminal in the folder containing the v0.4.0 Apple silicon DMG, run the following command and compare the result with the line for that filename in `SHA256SUMS.txt`.

```bash
shasum -a 256 900API_0.4.0_aarch64.dmg
```

On Linux, use `sha256sum` instead of `shasum -a 256`. In Windows PowerShell, an example for the offline installer is below.

```powershell
Get-FileHash .\900API_0.4.0_x64-offline-setup.exe -Algorithm SHA256
```

Compare the displayed hash with the matching filename in `SHA256SUMS.txt`. A mismatch means you should stop and download the files again. A matching checksum confirms that the file matches the manifest. It cannot verify the publisher’s identity. Obtain both from the official release page.

## Install and open

- On macOS, open the DMG and drag 900API to Applications.
- On Windows, open the chosen setup EXE or MSI and follow the installer.
- On Linux, install the DEB or RPM using your distribution's package tools, or make the AppImage executable and open it.

900API release builds do not have a verified publisher signature. macOS builds use an ad hoc signature and are not notarized. Windows SmartScreen or macOS Gatekeeper may show a warning. Read the warning, check the download source and checksum, and follow your organization's policies. If the warning is unexpected or you are unsure, stop and ask someone you trust before opening the file. See [Public Releases](PUBLIC_RELEASE.md) for platform notes.

## Try and save a local request

These steps use the English labels. In the 0.4.1 source build you can use the globe at the bottom of the sidebar to switch language. On a shared computer, open the [privacy settings](../README.md#use-a-shared-computer) before entering private data. Saved collections remain available to others using the same account.

1. Open 900API and choose **REST**, then **Try offline**.
2. Select **Send**. The built-in example returns `200 OK` from your own computer.
3. Select **Save**, choose or create a collection, and confirm the save.
4. Quit and reopen 900API. Expand the collection and open the saved request. Select **Send** to try it again.

In 0.4.1, if you switch tools or request tabs before the Save dialog opens, return to the request and select **Save** again. Updating a saved request keeps it in its current collection. To move it, open **Collections** and drag the request onto the destination collection.

## Upgrade

Save important work before quitting the old version. Install the new package for your platform and open it under the same operating-system account. Check your collections and selected environment before sending requests. For an extra copy of saved work, use the [workspace backup instructions](../README.md#back-up-or-move-your-workspace). Keep the backup private because it contains environment values and may contain credentials.
