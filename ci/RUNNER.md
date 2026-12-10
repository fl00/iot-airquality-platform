# CI runners

The pipelines run on two project runners on one ARM64 host (Ubuntu 24.04, 2 vCPU, 12 GB, Oracle Cloud), reached by the maintainer over Tailscale. The GitLab.com shared runners are disabled for the project (Settings > CI/CD > Runners): their monthly compute minutes ran out.

| Runner | Tags | Takes | Docker settings |
| :--- | :--- | :--- | :--- |
| `oracle-arm64` | `arm64` | every untagged job | defaults: not privileged, default seccomp and AppArmor profiles |
| `oracle-arm64-buildah` | `buildah` | `ci-image`, `dast:target-image` only | not privileged; `/dev/fuse` and unconfined seccomp and AppArmor, for rootless Buildah |

No job is privileged and the Docker socket is never mounted, and job containers cannot reach the tailnet (see Network below). Buildah runs as the unprivileged `build` user in a user namespace; it needs the `unshare` and `mount` system calls that the default profiles block, so only the image-building jobs get them.

`/etc/gitlab-runner/config.toml` (tokens omitted): `concurrent = 2`, `limit = 1` on the Buildah runner, and for it, under `[runners.docker]`:

```toml
devices = ["/dev/fuse"]
security_opt = ["seccomp=unconfined", "apparmor=unconfined"]
```

## Setting up a host

1. Install `docker-ce` (download.docker.com) and `gitlab-runner` (packages.gitlab.com) from their apt repositories.
2. Create the two runners in Settings > CI/CD > Runners > New project runner, with the tags above (`run untagged` for the first one only), then on the host, for each: `sudo gitlab-runner register --url https://gitlab.com --token <token> --executor docker --docker-image alpine:3.22`.
3. Edit `/etc/gitlab-runner/config.toml` as above, then `sudo systemctl restart gitlab-runner`.
4. Add the egress firewall, log rotation and weekly cleanup below, then restart Docker while no job runs: a restart kills running jobs, which GitLab keeps showing as running until they are cancelled and retried.

## Network

The host is on the maintainer's Tailscale network, so a compromised job could otherwise reach every machine of it. `runner-egress-firewall.service` (`/usr/local/sbin/runner-egress-firewall.sh`) puts a `RUNNER-EGRESS` chain at the top of `FORWARD` for traffic from the job containers (`docker0`, `br-+`):

| Destination | Verdict |
| :--- | :--- |
| `169.254.169.254` port 53 (Oracle Cloud DNS) | allowed |
| `169.254.0.0/16` (instance metadata and other link-local services) | rejected |
| `100.64.0.0/10` and interface `tailscale0` (tailnet) | rejected |
| anything else (internet: gitlab.com, registries, crates.io, PyPI) | allowed |

The unit is `PartOf` and `WantedBy` both `docker.service` and `tailscaled.service`, so the rules come back whenever either restarts and re-creates its own rules.

## Disk and logs

- `/etc/docker/daemon.json` caps container logs at 3 files of 10 MB (`json-file` driver).
- `docker-weekly-prune.timer` (Sundays 03:00) runs `/usr/local/sbin/docker-weekly-prune.sh`: stopped containers older than a day, unused images and build cache older than a week, unused volumes. Objects in use are never removed.

Both architectures of the ingestor build on this host (`rust-lld` cross-links the other one). The host also runs other software, including a headless Claude Code: a job escaping its container would reach it, which the settings above make unlikely but not impossible.
