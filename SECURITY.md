# Security policy

## Supported versions

Security fixes are released for the latest minor version of PortLab
(currently 1.0.x). Please update to the newest release before reporting.

## Reporting a vulnerability

**Please do not open a public issue for security problems.**

Report privately through GitHub:
**[Report a vulnerability](https://github.com/trungdoanhong/PortLab/security/advisories/new)**
(repository → *Security* tab → *Report a vulnerability*).

Include, if you can:

- the PortLab version and operating system,
- what an attacker could do (e.g. code execution from a workspace, plugin or
  script file; reading files outside what the user chose; a malicious device or
  network peer crashing the app),
- steps or a file to reproduce it.

We aim to acknowledge reports within **7 days** and to ship a fix or mitigation
within **90 days**. We will credit you in the advisory unless you prefer
otherwise.

## Scope notes

- Workspace files (`.portlab.json`), plugins and JavaScript test scripts are
  meant to be shared. Anything that lets such a file escape its sandbox (run
  programs, read or write arbitrary files, reach the network without the user
  opening a session) is in scope.
- Data received from serial devices or network peers is untrusted input; crashes
  or hangs caused by it are in scope.
- Opening a TCP server or UDP session on `0.0.0.0` exposes it to your network
  by design; that alone is not a vulnerability.

Tiếng Việt: vui lòng **không** báo lỗ hổng qua issue công khai. Dùng nút
*Report a vulnerability* ở tab *Security* của repository để báo riêng tư.
