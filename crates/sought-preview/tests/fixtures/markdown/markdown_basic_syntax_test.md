# Markdown Basic Syntax Unit Test

This document contains all elements from the [Markdown Guide Basic Syntax](https://www.markdownguide.org/basic-syntax/) specification for testing Markdown parsers and viewers.

---

## 1. Headings

# Heading Level 1
## Heading Level 2
### Heading Level 3
#### Heading Level 4
##### Heading Level 5
###### Heading Level 6

Alternate Heading Level 1
=========================

Alternate Heading Level 2
-------------------------

---

## 2. Paragraphs

This is the first paragraph. It is separated from the next paragraph by a single blank line.

This is the second paragraph. It spans multiple lines in the raw source,
which should be rendered as a single continuous paragraph by the Markdown viewer.

---

## 3. Line Breaks

This is the first line with two trailing spaces.  
And this is the second line.

This is a line with an HTML break tag.<br>
And this is the line immediately following it.

Also test lines with HTML5 break.<br />
This should be below.

---

## 4. Emphasis

### Bold

- I just love **bold text** using asterisks.
- I just love __bold text__ using underscores.
- Mid-word bold: Love**is**bold.

### Italic

- Italicized text is the *cat's meow* using asterisks.
- Italicized text is the _cat's meow_ using underscores.
- Mid-word italic: A*cat*meow.

### Bold and Italic

- This text is ***really important*** (triple asterisks).
- This text is ___really important___ (triple underscores).
- This text is __*really important*__ (underscores + asterisks).
- This text is **_really important_** (asterisks + underscores).
- Mid-word bold and italic: This is really***very***important text.

---

## 5. Blockquotes

### Single Paragraph Blockquote

> Dorothy followed her through many of the beautiful rooms in her castle.

### Multi-Paragraph Blockquote

> Dorothy followed her through many of the beautiful rooms in her castle.
>
> The Witch bade her clean the pots and kettles and sweep the floor and keep the fire fed with wood.

### Nested Blockquotes

> Dorothy followed her through many of the beautiful rooms in her castle.
>
>> The Witch bade her clean the pots and kettles and sweep the floor and keep the fire fed with wood.

### Blockquotes with Other Elements

> #### The quarterly results look great!
>
> - Revenue was off the chart.
> - Profits were _higher_ than ever.
>
> *Everything* is going according to **plan**.

---

## 6. Lists

### Ordered Lists

Standard sequential numbering:

1. First item
2. Second item
3. Third item
4. Fourth item

All ones (should still render sequentially):

1. First item
1. Second item
1. Third item
1. Fourth item

Out-of-order numbers (should still render sequentially starting at 1):

1. First item
8. Second item
3. Third item
5. Fourth item

Nested ordered list:

1. First item
2. Second item
3. Third item
    1. Indented item
    2. Indented item
4. Fourth item

### Unordered Lists

Using dashes:

- First item
- Second item
- Third item

Using asterisks:

* First item
* Second item
* Third item

Using plus signs:

+ First item
+ Second item
+ Third item

Nested unordered list:

- First item
- Second item
- Third item
    - Indented item
    - Indented item
- Fourth item

Starting an unordered list item with an escaped number:

- 1968\. A great year!
- I think 1969 was second best.

### Adding Elements in Lists

1. List item with an extra paragraph.

    This is a second paragraph nested inside the first list item (indented 4 spaces).

2. List item with a blockquote:

    > A blockquote inside a list item.

3. List item with an indented code block (indented 8 spaces):

        <html>
          <head>
            <title>Test</title>
          </head>
        </html>

4. List item with an image:

    ![Placeholder Image](https://via.placeholder.com/150 "Placeholder")

5. List item with a nested unordered list:
    - Sub-item A
    - Sub-item B

---

## 7. Code

### Inline Code

At the command prompt, type `nano`.

### Escaping Backticks

``Use `code` in your Markdown file.``

### Indented Code Block

    <html>
      <head>
        <title>Indented Code Block</title>
      </head>
      <body>
        <p>Hello, world!</p>
      </body>
    </html>

---

## 8. Horizontal Rules

Three asterisks:

***

Three dashes:

---

Underscores:

_________________

---

## 9. Links

### Inline Links

My favorite search engine is [Duck Duck Go](https://duckduckgo.com).

### Links with Titles

My favorite search engine is [Duck Duck Go](https://duckduckgo.com "The best search engine for privacy").

### URLs and Email Addresses (Autolinks)

- <https://www.markdownguide.org>
- <fake@example.com>

### Formatting Links

- Bold link: I love supporting the **[EFF](https://eff.org)**.
- Italic link: This is the *[Markdown Guide](https://www.markdownguide.org)*.
- Code link: See the section on [`code`](#7-code).

### Reference-Style Links

In a hole in the ground there lived a hobbit. Not a nasty, dirty, wet hole, filled with the ends
of worms and an oozy smell, nor yet a dry, bare, sandy hole with nothing in it to sit down on or to
eat: it was a [hobbit-hole][1], and that means comfort.

Here is another reference link using a [named label][hobbit-ref] and one with a [space before the bracket] [2].

[1]: https://en.wikipedia.org/wiki/Hobbit#Lifestyle "Hobbit lifestyles"
[hobbit-ref]: https://en.wikipedia.org/wiki/The_Hobbit 'The Hobbit Wikipedia'
[2]: <https://www.markdownguide.org/basic-syntax/> (Markdown Basic Syntax)

---

## 10. Images

### Inline Image with Alt Text and Title

![Placeholder 200x100](https://via.placeholder.com/200x100 "Sample Image Title")

### Linking Images

[![Clickable Placeholder](https://via.placeholder.com/150x50 "Click me")](https://www.markdownguide.org)

---

## 11. Escaping Characters

All escapable characters in Basic Syntax:

- Backslash: \\
- Backtick: \`
- Asterisk: \*not italic\*
- Underscore: \_not italic\_
- Curly braces: \{ \}
- Square brackets: \[ \]
- Angle brackets: \< \>
- Parentheses: \( \)
- Pound sign: \# Not a heading
- Plus sign: \+ Not a list item
- Minus sign (hyphen): \- Not a list item
- Dot: 1\. Not an ordered list
- Exclamation mark: \!
- Pipe: \|

---

## 12. HTML

### Inline HTML

This **word** is bold using Markdown, and this <em>word</em> is italic using HTML.
You can also use <strong>strong</strong> tags inline.

### Block-Level HTML

<div>
  <p>This is a paragraph inside an HTML <code>div</code> block.</p>
</div>
