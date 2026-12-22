# Webhook Setup

## Endpoint

- Default port: 9393 (`webhook.port`)
- Endpoint: `http://<daemon-host>:9393/webhook`
- Health check: `http://<daemon-host>:9393/health`
- Authentication: `webhook.secret`, sent as `Authorization: Bearer <secret>`. It is required when `webhook.bind_addr` is not loopback.

## Enabling

Change the settings with the `config` tools (`set_config` / `unset_config`, always available), never by editing `config.toml`:

1. See the current state: `explain_config_key("webhook.enabled")`, and the same for `webhook.port`, `webhook.bind_addr` and `webhook.auto_analyze`. Each shows its current value.
2. `set_config` each key that needs changing, for example `webhook.enabled` = `true`. The user approves each change.
3. Set the secret with `set_config_secret("webhook.secret")`. The user types it into a hidden prompt, and it never passes through the chat. Do not ask the user to paste it into the conversation.
4. The listener keys (`enabled`, `port`, `bind_addr`, `auto_analyze`, `dedup_window`) wait for a restart: each `set_config` result names them under "waiting for a restart". Offer `restart_daemon`. The user approves it, the daemon restarts after your answer, and the chat reconnects. `webhook.secret` applies at once.

## Routing

An accepted alert becomes a notice. With the default routes, an alert at `warning` or above is written to every session's history and shown as a one-line chat notice. It is also passed to the runbook analysis, which needs `auto_analyze = true`, and the analysis may start a ghost shell. Lower severities, and severities the daemon does not recognise, reach only the alert registry and the event log. To change this, add `[[notifications.route]]` tables in `config.toml`, for example to analyse `info` alerts for one alert name:

```toml
[[notifications.route]]
sink = "analyze"
min_severity = "info"
names = ["HighDiskUsage"]
```

Routes apply live: `set_config` reloads the daemon after each change. To add
a route, `set_config("notifications.route[N]", "{ sink = …, min_severity =
… }")` where `N` is the number of routes already there (`explain_config_key`
shows them; `N` equal to the number appends one). To change one route, set
its key (`notifications.route[1].min_severity`). To remove one,
`unset_config("notifications.route[i]")`. See `config-reference` for the
default routes and the filter keys.

## Prometheus Alert Rule

Create `/etc/prometheus/rules/<topic>.yml` on the Prometheus host. Alert name must be CamelCase:

```yaml
groups:
  - name: daemoneye
    rules:
      - alert: HighDiskUsage
        expr: >
          (node_filesystem_size_bytes{fstype!~"tmpfs|overlay"}
           - node_filesystem_free_bytes{fstype!~"tmpfs|overlay"})
          / node_filesystem_size_bytes{fstype!~"tmpfs|overlay"} > 0.90
        for: 5m
        labels:
          severity: critical
        annotations:
          summary: "Disk usage above 90% on {{ $labels.instance }}"
          description: "{{ $labels.mountpoint }} is at {{ $value | humanizePercentage }}"
```

Reload: `curl -X POST http://localhost:9090/-/reload`

## Alertmanager Receiver

Add to `/etc/prometheus/alertmanager.yml` on the Alertmanager host:

```yaml
receivers:
  - name: daemoneye
    webhook_configs:
      - url: 'http://<daemon-host>:9393/webhook'
        send_resolved: true
        # http_config:
        #   authorization:
        #     credentials: '<secret>'

route:
  receiver: daemoneye
  routes:
    - matchers:
        - severity =~ "warning|critical"
      receiver: daemoneye
```

Reload: `curl -X POST http://localhost:9093/-/reload`
Verify: `amtool check-config /etc/alertmanager/alertmanager.yml`

## Grafana Unified Alerting (Grafana 9+)

In Alerting → Contact points, create a Webhook contact point:

- URL: `http://<daemon-host>:9393/webhook`
- Method: POST
- If secret set: add `Authorization: Bearer <secret>` custom header

Via API on the Grafana host:

```bash
curl -X POST http://localhost:3000/api/v1/provisioning/contact-points \
  -H 'Content-Type: application/json' -u admin:admin \
  -d '{"name":"daemoneye","type":"webhook","settings":{"url":"http://<daemon-host>:9393/webhook","httpMethod":"POST"}}'
```

## Grafana Legacy Alerting (< 9)

Alert Rules → Notifications → add Webhook channel with URL `http://<daemon-host>:9393/webhook`.
Legacy payloads (top-level `"state"` field) are detected and parsed automatically.

## Test the Pipeline

```bash
curl -s -X POST http://<daemon-host>:9393/webhook \
  -H 'Content-Type: application/json' \
  -d '{"alerts":[{"status":"firing","labels":{"alertname":"TestAlert","severity":"warning"},"annotations":{"summary":"Integration test","description":"Verify DaemonEye webhook is working"},"fingerprint":"test-001"}]}'
```

Expected: `200` response, a one-line notice in each connected chat, `webhook_alert` in `~/.daemoneye/var/log/events/events-<date>.jsonl`.

Check recent events: `search_repository("webhook_alert", kind:"events")`

## Self-Setup Workflow

1. `write_runbook("kebab-alertname", content)` — create before the alert rule
2. Create Prometheus alert rule (CamelCase alertname)
3. Configure Alertmanager or Grafana to route to DaemonEye webhook
4. Optionally add `schedule_command` watchdog as fallback
5. Send test alert to confirm end-to-end delivery
