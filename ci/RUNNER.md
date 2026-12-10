# CI runners

The pipelines run on two project runners on one ARM64 host (Ubuntu 24.04, 2 vCPU, 12 GB, Oracle Cloud), reached by the maintainer over Tailscale. The GitLab.com shared runners are disabled for the project (Settings > CI/CD > Runners): their monthly compute minutes ran out.

| Runner | Tags | Takes | Docker settings |
| :--- | :--- | :--- | :--- |
| `oracle-arm64` | `arm64` | every untagged job | defaults: not privileged, default seccomp and AppArmor profiles |
| `oracle-arm64-buildah` | `buildah` | `ci-image`, `dast:target-image` only | not privileged; `/dev/fuse` and unconfined seccomp and AppArmor, for rootless Buildah |

No job is privileged and the Docker socket is never mounted. Buildah runs as the unprivileged `build` user in a user namespace; it needs the `unshare` and `mount` system calls that the default profiles block, so only the image-building jobs get them.

`/etc/gitlab-runner/config.toml` (tokens omitted): `concurrent = 2`, `limit = 1` on the Buildah runner, and for it, under `[runners.docker]`:

```toml
devices = ["/dev/fuse"]
security_opt = ["seccomp=unconfined", "apparmor=unconfined"]
```

## Setting up a host

1. Install `docker-ce` (download.docker.com) and `gitlab-runner` (packages.gitlab.com) from their apt repositories.
2. Create the two runners in Settings > CI/CD > Runners > New project runner, with the tags above (`run untagged` for the first one only), then on the host, for each: `sudo gitlab-runner register --url https://gitlab.com --token <token> --executor docker --docker-image alpine:3.22`.
3. Edit `/etc/gitlab-runner/config.toml` as above, then `sudo systemctl restart gitlab-runner`.
4. `/etc/cron.weekly/docker-prune` runs `docker system prune --all --force --filter until=168h`: images and layers otherwise fill the disk.

Both architectures of the ingestor build on this host (`rust-lld` cross-links the other one). The host also runs other software: a job escaping its container would reach it, which the settings above make unlikely but not impossible.
