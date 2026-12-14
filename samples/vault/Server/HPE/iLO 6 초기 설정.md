---
title: HPE iLO 6 초기 설정
tags: [hpe, ilo, server]
vendor: HPE
model: ProLiant DL380 Gen11
customer: 라마바물산
---
# HPE iLO 6 초기 설정

1. 부팅 중 **F9** → System Utilities → System Configuration → iLO 6 Configuration Utility
2. Network Options 에서 고정 IP 설정
3. User Management 에서 관리자 계정 추가 (기본 계정 비밀번호는 장비 태그 참고)

## OS에서 iLO 정보 확인 (hponcfg)

```bash
hponcfg -w /tmp/ilo.xml
grep -i "IP_ADDRESS" /tmp/ilo.xml
```

## REST API로 펌웨어 버전 확인

```bash
curl -sk -u admin:****** https://ilo-host/redfish/v1/Managers/1 | jq .FirmwareVersion
```

펌웨어 작업은 [[DL380 Gen11 펌웨어 업데이트]] 참고.
