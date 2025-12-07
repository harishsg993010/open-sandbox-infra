#!/bin/sh
# Init wrapper that starts the guest agent before /sbin/init
# This script is run as PID 1 by the kernel (init=/init-wrapper.sh)

# Start the guest agent in background
/usr/bin/python /root/agent.py &

# Now exec the real init
exec /sbin/init
