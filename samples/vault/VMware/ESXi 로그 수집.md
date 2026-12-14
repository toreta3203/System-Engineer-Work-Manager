---
tags: [vmware, esxi, log]
vendor: VMware
version: ESXi 8.0 U3
---
# ESXi 로그 수집

## 지원 번들 생성

```bash
vm-support -w /vmfs/volumes/datastore1
```

## 주요 로그 위치

| 로그 | 경로 |
|---|---|
| vmkernel | /var/log/vmkernel.log |
| hostd | /var/log/hostd.log |
| vobd | /var/log/vobd.log |

```bash
tail -f /var/log/vmkernel.log | grep -i -E "scsi|nmp|link"
```
