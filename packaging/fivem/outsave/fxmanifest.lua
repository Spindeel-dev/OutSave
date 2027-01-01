fx_version 'cerulean'
game 'gta5'
lua54 'yes'

name 'outsave'
description 'Saves OutSave clips for players when something worth keeping happens'
author 'OutSave open source project'
version '1.1.0'
repository 'https://github.com/Spindeel-dev/ReClip'

shared_script 'config.lua'
client_script 'client.lua'
server_script 'server.lua'

-- Scripts that still use the old name (exports.reclip) keep working.
provide 'reclip'

ui_page 'html/index.html'
files { 'html/index.html' }
