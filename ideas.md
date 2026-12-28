- Information for the User: README.md, app icon
- Create full-featured test fixture for e2e testing and automatically exporting app screenshots (for README)
- quick actions depending on folder content (cargo run, git status, ...)
- drag drop (to other applications as well)
- paste files from clipboard

The next milestone is marking files and file operations:
1. Add operations for the file where the cursor currently sits: F3 view file, F4 edit file.
2. Add operations to the current folder: F9 open terminal, F7 create folder, Shift+F4 dialog for entering file name, on OK edit that new file.
3. Mark / unmark files with spacebar and right-click.
4. In the top toolbar, add a "Mark" menu with options:  "Select All" (Ctrl+A), "Select None" (Ctrl+Shift+A), "Select all with same extension" (Ctrl+Numpad Plus)op
5. On the selected files add file operations (F5: copy selected files to the other panel, F6: move selected files to the other panel)
