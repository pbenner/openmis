# OpenMIS for Linux

OpenMIS Desktop connects to an OpenMIS server and presents the same research
workflows as the browser application. It needs a network connection; offline
editing is not supported. The desktop uses native file choosers for uploads,
downloads and metadata exports.

## Availability and requirements

The current packages are development builds. T125's browser and packaged desktop
workflow matrix has passed on all combinations below; the measured builds and
evidence are recorded in [US6 acceptance](../artifacts/acceptance/us6.json).
Complete SDK/administration, load, representative-user evaluation and final
compatibility qualification remain pending.
See [implementation status](../specs/001-openmis-foundation/implementation-status.md)
for the actual evidence and remaining work.

The measured workflow environments are:

| System | Architecture | Display | Packages |
| --- | --- | --- | --- |
| Ubuntu 22.04 | x86-64 | X11 and Wayland | Debian package and AppImage |
| Ubuntu 24.04 | x86-64 | X11 and Wayland | Debian package and AppImage |
| Debian 12 | x86-64 | X11 and Wayland | Debian package and AppImage |

These runs used distribution mount namespaces sharing Linux 6.8.0-151-generic,
software graphics, and Weston on X11 for Wayland sessions. They do not qualify
separate distribution kernels or hardware graphics drivers. Package creation and
a successful runtime check alone do not certify these workflows.

The application requires Linux 5.6 or newer, glibc 2.35 or newer, GTK 3.24 or newer
in the GTK 3 series, and WebKitGTK 4.1 version 2.40 or newer. Sign-in requires an
unlocked Secret Service collection in your desktop session, such as GNOME
Keyring or KeePassXC with Secret Service integration enabled. Browser-based
sign-in also requires a system browser and the return address supplied by your
installation administrator. Actual tested versions are pinned in the
[client environment manifest](../fixtures/manifests/client-environments.json).

## Install and start

Obtain the package and its matching checksum/build receipt from your installation
administrator. The examples below use the current development package names;
replace them with the version you received.

For a Debian package, install its dependencies through the package manager:

```sh
sudo apt install ./OpenMIS_0.1.0_amd64.deb
openmis
```

You can also launch **OpenMIS** from the desktop application menu. The package
recommends a Secret Service provider and desktop URL-opening utilities.

For an AppImage, make the downloaded file executable and start it:

```sh
chmod u+x ./OpenMIS_0.1.0_amd64.AppImage
./OpenMIS_0.1.0_amd64.AppImage
```

If the AppImage runtime cannot mount its filesystem, its extraction mode is
available:

```sh
./OpenMIS_0.1.0_amd64.AppImage --appimage-extract-and-run
```

The AppImage bundles application libraries, but still needs a compatible host,
display session and credential service. It does not supply an OpenMIS server.

## Connect to a workspace

1. On **Choose your workspace**, enter a **Workspace name**.
2. Enter the **Server API address** supplied by your administrator. It must be an
   HTTPS URL ending in `/api/v1/`, for example
   `https://research.example.org/api/v1/`. Do not include credentials, a query or
   a fragment in this address.
3. If your installation uses browser sign-in, enter its exact registered
   **Browser sign-in return address**. This is a separate local HTTP callback
   with an explicit loopback IP address and port. Leave it blank for user name
   and password sign-in.
4. Choose **Save workspace**, then select the saved workspace.
5. Choose the sign-in provider offered by the server and complete its sign-in
   flow. For browser sign-in, return to OpenMIS after the browser confirms that
   it received the response.

**Allow HTTP for a server on this computer** permits HTTP only for a loopback
server. Use it only when configuring such a local installation. It does not
permit HTTP to a remote host.

Use **Switch workspace** to select another saved connection, or **Edit** beside a
saved workspace to change its settings. Connections have separate endpoint and
credential identities. Changing the active connection stops local file work;
inspect any previously accepted operation on its original server.

OpenMIS checks the server contract and available operations before showing
restricted workflows. An expired session returns you to sign-in. An incompatible
server requires a compatible client/server combination from your administrator.
Permissions and installation write mode can also make an action unavailable.

After saving or changing a record's lifecycle, wait for the recorded outcome. If
a status check is temporarily unavailable, use **Refresh save status** or
**Refresh lifecycle status** as offered. This checks the existing operation;
starting another change is unnecessary.

## Credentials and local state

Session tokens are stored in the Linux Secret Service and used by the native
transport. They are not stored in workspace preferences or web local storage.
If the credential collection is locked or unavailable, unlock or start that
service and retry sign-in; there is no plaintext token fallback.

**Sign out** clears the local session and requests server revocation. If OpenMIS
reports that sign-out could not complete, local access has ended, but server
revocation or credential-store cleanup may still need attention. Switching
workspaces is not a request to revoke the previous server session.

Preferences contain saved server addresses, workspace names and an instance
identity. The preferences directory also contains non-secret revocation markers;
keep it intact when troubleshooting a failed sign-out. Cache data includes the
webview's local state. Neither directory is the server's research database or
file store.

## Upload, pause and recover

Open the owner record and choose **Attach files here**, or use its dataset
registration action when creating a dataset. Choose **Select files** or
**Select directory**, then **Start or resume staging**. Directory selection keeps
relative paths, including the selected directory's name; empty directories are
not included. Choosing files alone does not upload them.

**Pause local work** stops after the current bounded request. Accepted chunks
remain staged until the displayed expiry. To resume, open the same transfer,
select the original files using the same selection mode, and choose
**Start or resume staging**. Paths, sizes and already accepted content must
match. A changed file is rejected rather than silently mixed with staged bytes.

After staging completes, choose **Publish staged files**. Staging completion is
not publication. Wait for **Published successfully** and the recorded resources,
or use **Inspect operation outcome** to see an outstanding operation. Closing a
page or application stops local work but does not cancel accepted server work.

If a response is lost, use **Refresh transfer status** and inspect the existing
operation before starting new work. **File transfers** lets you enter a retained
transfer identifier, and **Operations** lists work you can access. Recovery
metadata in the current webview session helps preserve the original request;
reselect local files when requested. A new application session may require you
to locate the transfer through its identifier or operation.

**Cancel transfer** requests cancellation. Read the resulting state: cancellation
can be too late once publication has committed. An expired transfer cannot be
resumed; choose **Start a new transfer** and select the files again. Both expiry
and cancellation preserve an explicit server outcome.

## Download and export

Choose **Save verified download** and select a new filename in a writable directory
in the native dialog. Existing files are not overwritten. **Pause download** retains
the confirmed local offset while the page is open; **Resume download** requests the
remaining range of the same file version.
Completion requires the exact size and SHA-256 to match.

**Cancel download** discards the owned partial destination when possible. If
cleanup fails, the application asks you to inspect that destination. Leaving the
page or ending the session closes local selections; choose a fresh destination
when restarting. Download resume is not a promise of recovery across an
application restart.

Proposal and activated metadata model exports also use a new filename at an
approved native save destination. These exports contain metadata, not the
associated research files.
File descriptions and named snapshot labels are OpenMIS-only information kept in
its control database; openBIS 7.0.0 does not expose those fields.

## Directories and running outside the checkout

The installed launcher discovers its sibling executable; UI resources are bundled
with the application. Neither launching from another directory nor making the
application directory read-only requires a source checkout. Preferences and
caches must remain writable in their own locations.

By default, the platform directory resolver uses the application identifier
`org.openmis.desktop` below the user's configuration and cache roots. On Linux
these are normally `$XDG_CONFIG_HOME/org.openmis.desktop` and
`$XDG_CACHE_HOME/org.openmis.desktop`, falling back to the standard user
configuration and cache directories when those variables are unset.

Explicit command-line overrides take precedence over those defaults:

```sh
openmis \
  --preferences-dir "$HOME/OpenMIS workspace/preferences" \
  --cache-dir "$HOME/OpenMIS workspace/cache"
```

The same options can follow the AppImage executable. Each option accepts one
absolute path. Preferences and cache must be separate, non-nested directories;
relative paths, repeated options and symlink roots are rejected. Only one running
application may own a preferences directory. Use distinct preferences and cache
directories for independent instances. Server addresses are configured through
workspace profiles, not inferred from the working directory.

## Troubleshooting

| Message or symptom | Action |
| --- | --- |
| Missing GTK or WebKitGTK libraries | Install the distribution dependencies identified by the launcher, or obtain the correct package for the system. |
| Credential service unavailable | Start/unlock your desktop's Secret Service provider and retry. |
| Workspace address rejected | Check HTTPS, the trailing `/api/v1/`, and the separately configured callback address. |
| Browser sign-in cannot receive the response | Check the exact administrator-provided callback and whether another application occupies its port. |
| Application configuration cannot open | Check absolute, separate writable state directories and whether another instance owns the preferences directory. |
| Selected files rejected | Use regular files with distinct relative names; directory selections cannot include symlinks or special files. Resume with the original content and selection mode. |
| Transfer or operation remains pending | Refresh its recorded state. Do not treat an interrupted response as failure or start duplicate work. |

`openmis --runtime-check` reports basic application and GTK information without
opening the workspace. It does not test sign-in, transfers or the complete
graphical environment. The equivalent option can follow the AppImage executable.
For developer qualification commands and evidence rules, see
[graphical tests](graphical-tests.md).
