# A test profile for lamco-dbus-tools: The session bus through Firejail's
# proxy, with only the portal granted.
dbus-user filter
dbus-user.talk org.freedesktop.portal.Desktop
dbus-system none
