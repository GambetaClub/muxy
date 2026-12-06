# Remote Servers

The desktop app can work with projects on other computers by
[pairing](#pair-with-another-computer) with them. Each computer runs its
own `muxy-server`, so remote terminals keep running when you disconnect, just
like local ones. Remote projects sit in the same sidebar as local ones, under
their server's heading.

```mermaid
flowchart LR
    APP["Desktop app"] -->|"TLS after pairing"| REMOTE["muxy-server<br/>on the other computer"]
```

## In the desktop app

1. [Pair](#pair-with-another-computer) with the other computer.
2. Expand it in the sidebar, then add projects with its **Add Project →
   Folder…**, which browses its folders.

- Servers start disconnected each time Gambeterm opens, and their projects show
  what was last known. Opening one of a server's projects or tabs, expanding it
  in the sidebar before its projects are known, or **Connect** in its menu
  connects it. So does renaming or removing one of its projects, which waits
  for it. A server you add or pair connects right away. Its terminals that
  have nothing to show yet say it is disconnected, with **Connect**.
- A connected server that drops reconnects on its own, waiting longer each time. It stops
  retrying when the other computer no longer accepts this one.
- Right-click a server in the **Servers** popover for its actions, or hover it
  and use its pencil to edit it.
- Put servers in a **Group** from **Pair with Link…** or **Edit…**, or with
  **Move to Group** in their menu. The popover and **Settings → Servers** list
  them by group. In `settings.toml`, it is `group = "…"`.
- **Manage Servers…** opens **Settings → Servers**. Under **Other Servers** it
  has every server by group:
  - Tick servers' boxes, or **Select all**, to act on several; `Shift`-click a
    box to tick a range. The bar above the list connects, disconnects,
    regroups, or forgets the ticked servers, and so does right-clicking one.
  - Each group heading connects its servers, and renames or deletes the group.
    Deleting a group keeps its servers.
- **Disconnect** hangs up without ending terminals there. The server stays
  disconnected until you connect it or open one of its projects.
- **Forget** a server to remove it and its projects from this app. Nothing on
  the server changes.
- The status bar shows the current project's server, with connect, restart,
  and stop.

### In the sidebar

The sidebar lists every server under its own heading: **This Mac** (**This
Computer** on Linux) first, then the others in the Servers popover's order.
Each heading shows how its server is doing, and clicking it expands or
collapses that server's Home, projects, and **Add Project** row. This computer
starts expanded and the others collapsed, and the app remembers each choice,
also after a restart. Opening something on a collapsed server, such as from
**New Tab in Project…**, expands it, and expanding a server that hasn't listed
its projects yet connects to it. Workspaces filter the projects under every
heading, and **Focus Current Project** shows only the current project, without
headings. To list only this computer's projects, turn off **Settings →
Appearance → Show other servers in the sidebar**; the Servers button still
manages the others, and **New Tab in Project…** still offers their projects.

Nothing switches the app between servers. **Add Project** adds to its own
server; ⌘O and **New Tab in Project…** browse the current project's server, and
the latter also offers every server's projects and the other servers by name.

Terminals that another client, such as a phone or the terminal UI, shows on
this computer's server open here as tabs in their project, without taking
focus. Terminals other clients show on another computer's server, and those
nobody shows, such as detached ones, stay in **Existing Terminals**. Closing or
detaching one here leaves it running for the clients still showing it, and the
app doesn't open it here again. It stays in **Existing Terminals** to open it
again.

### Pair with another computer

Pairing needs Gambeterm on both computers, which can reach each other on the
network or through a VPN.

1. On the other computer, open **Settings → Servers** (**Manage Servers…** in the
   sidebar's **Servers** popover). Under **Clients**, turn on **Allow
   clients**, choose **Show Pairing Code**, then **Copy Link**.
2. Here, in the **Servers** popover or **Settings → Servers**, choose **Pair with
   Link…** and paste it.

A paired computer can be stopped from here, but not restarted. This computer is listed under **Clients** in the other
computer's **Settings → Servers**, where **Revoke** disconnects it. If it was revoked or reset, paste a
new link in its **Edit…** form to pair again.

## From a shell

Put `--host` first to use another computer's server:

```bash
muxy --host devbox                 # terminal UI
muxy --host devbox project list    # any CLI command
muxy --host ssh://me@devbox:2222   # with a user and port
```

`--host` takes `user@host`, an `~/.ssh/config` alias, or
`ssh://user@host:port`. It never prompts, so use a key or an agent. Folder
arguments must be absolute paths on that computer.

## Working with remote files

- Files dropped or pasted into a remote terminal, or sent from the
  [composer](composer.md), are uploaded and their remote path is pasted.
- `Cmd`-clicking a remote file offers a read-only copy on this Mac, or its path.
- Git runs on the server. Pull request features need `gh` installed and signed
  in there.
- AI commit and pull request actions run on this Mac, so they only work when
  the project's folder also exists here.

## Updating

Gambeterm never updates a remote computer by itself. When versions can't talk,
the app says so; update Gambeterm on that computer to a compatible version.
