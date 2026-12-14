---
title: RHEL 9 GRUB 복구 절차
tags: [linux, rhel, boot]
os: RHEL 9.4
customer: 가나다전자
vendor: Red Hat
작성일: 2026-11-02
---
# RHEL 9 GRUB 복구 절차

커널 업데이트 후 부팅 메뉴가 사라졌을 때 사용한다. (샘플 문서 · 가짜 데이터)

## 1. 레스큐 모드로 부팅

설치 ISO로 부팅한 뒤 `Troubleshooting → Rescue` 를 선택한다.

```bash
chroot /mnt/sysimage
```

## 2. 설정 파일 재생성

```bash
grub2-mkconfig -o /boot/grub2/grub.cfg
```

UEFI 장비라면 경로가 다르다.

```bash
grub2-mkconfig -o /boot/efi/EFI/redhat/grub.cfg
```

## 3. initramfs 재생성

```bash
dracut -f --kver $(uname -r)
```

관련 문서: [[커널 업데이트 작업]] #grub
