#!/bin/sh
# deb: remove | purge | upgrade NEW-VERSION | ...; rpm: 0 on erase, 1 on upgrade.
case "$1" in
    remove | purge | 0) ;;
    *) exit 0 ;;
esac
[ -d /run/systemd/system ] && systemctl daemon-reload
# A session that could not be undone keeps its record, for a reinstall to
# finish; a reboot clears both.
if [ -z "$(find /run/routedroid/sessions -name '*.json' 2>/dev/null)" ]; then
    rm -rf /run/routedroid
fi
rm -rf /var/lib/routedroid # releases up to 0.1 kept state there
# dpkg removes the policy itself on purge.
[ "$1" = purge ] && groupdel routedroid 2>/dev/null
exit 0
