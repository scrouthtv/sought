# Markdown Extended Syntax Unit Test

This document contains elements from the [Markdown Guide Extended Syntax](https://www.markdownguide.org/extended-syntax/) specification for testing Markdown parsers and viewers.

## 1. Tables

### Basic Table

| Syntax      | Description |
| ----------- | ----------- |
| Header      | Title       |
| Paragraph   | Text        |

### Table with Alignment

| Syntax      | Description | Test Text     |
| :---        |    :----:   |          ---: |
| Left        | Center      | Right         |
| Header      | Title       | Here's this   |
| Paragraph   | Text        | And more      |

### Escaping Pipe Characters in Tables

| Character | Escaped Representation |
| --------- | ---------------------- |
| Pipe      | &#124; or \|           |

## 2. Fenced Code Blocks

### Basic Fenced Code Block (Backticks)

```
{
  "firstName": "John",
  "lastName": "Smith",
  "age": 25
}
```

### Basic Fenced Code Block (Tildes)

~~~
function greet(name) {
  return "Hello, " + name + "!";
}
~~~

### Syntax Highlighting

```json
{
  "firstName": "John",
  "lastName": "Smith",
  "age": 25
}
```

```python
def fibonacci(n):
    a, b = 0, 1
    for _ in range(n):
        yield a
        a, b = b, a + b
```

## 3. Footnotes

Here's a simple footnote,[^1] and here's a longer one.[^bignote]

[^1]: This is the first footnote.

[^bignote]: Here's one with multiple paragraphs and code.

    Indent paragraphs to include them in the footnote.

    `{ my code }`

    Add as many paragraphs as you like.

## 4. Heading IDs

### My Great Heading {#custom-id}

Jump directly to [My Great Heading](#custom-id) using its custom ID.

## 5. Definition Lists

First Term
: This is the definition of the first term.

Second Term
: This is one definition of the second term.
: This is another definition of the second term.

## 6. Strikethrough

~~The world is flat.~~ We now know that the world is round.

## 7. Task Lists

- [x] Write the press release
- [ ] Update the website
- [ ] Contact the media
  - [x] Draft email
  - [ ] Send email

## 8. Emoji

### Unicode Emoji

Gone camping! ⛺ Be back soon.
That is so funny! 😂

### Emoji Shortcodes

Gone camping! :tent: Be back soon.
That is so funny! :joy:

## 9. Highlight

I need to highlight these ==very important words==.

## 10. Subscript

Water's chemical formula is H~2~O.

## 11. Superscript

The area of a square is X^2^.

## 12. Automatic URL Linking

### Enabled

http://www.example.com

https://www.markdownguide.org/extended-syntax/

### Disabled (Using Code Formatting)

`http://www.example.com`