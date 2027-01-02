# Test Fixtures for verifying (regression testing) the Markdown Viewer

These are various tests for automatically testing the markdown preview.

When adding new files, generate the "golden" reference screenshot using
```bash
UPDATE_SNAPSHOTS=1 cargo test -p sought-preview --test markdown_visual -- --nocapture
```

## Basic Syntax Tests
- `markdown_basic_syntax_test.md`: start here, basic example for verifying markdown syntax
- `markdown_extended_syntax_test.md`: example derived from https://www.markdownguide.org/extended-syntax/

## TEST.md
This file is obtained from https://github.com/mxstbr/markdown-test-file and licensed under
```
MIT License

Copyright (c) 2017 Max Stoiber

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Further Reading
Further examples may be found on:
 - https://github.com/github/cmark-gfm/blob/master/test/pathological_tests.py
 - https://github.com/markdown-it/markdown-it/tree/master/test/fixtures/markdown-it
 - https://github.com/markedjs/marked/tree/master/test/specs
 - https://github.com/github/cmark-gfm/blob/master/test/spec.txt
 - https://github.com/commonmark/commonmark-spec/blob/master/spec.txt

