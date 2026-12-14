---
title: NIC Link Down 조치
tags: [network, troubleshooting]
customer: 가나다전자
---
# NIC Link Down 조치

서버 NIC 링크가 내려갔을 때 순서대로 확인한다. (샘플)

```bash
ip -br link
ethtool ens1f0
ethtool -S ens1f0 | grep -i -E "err|drop"
journalctl -k | grep -i "link is down"
```

1. 케이블·SFP 교체 확인
2. 스위치 포트 상태 확인 (`show interface status`)
3. 펌웨어/드라이버 버전 확인 → [[DL380 Gen11 펌웨어 업데이트]]
