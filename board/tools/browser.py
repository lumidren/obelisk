# -*- coding: utf-8 -*-
"""Where a Chromium or Chrome is, and the switches it needs."""
import os
import shutil

CANDIDATES = [os.environ.get('CHROME', ''), '/opt/pw-browsers/chromium', shutil.which('chromium') or '', shutil.which('chromium-browser') or '',
              shutil.which('google-chrome') or '', '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
              'C:/Program Files/Google/Chrome/Application/chrome.exe']
CHROME = next((c for c in CANDIDATES if c and os.path.exists(c)), CANDIDATES[-1])
# Chromium refuses to start its sandbox for root, which is who one is in a container.
SWITCHES = ['--headless=new', '--disable-gpu'] + (['--no-sandbox'] if hasattr(os, 'geteuid') and os.geteuid() == 0 else [])
