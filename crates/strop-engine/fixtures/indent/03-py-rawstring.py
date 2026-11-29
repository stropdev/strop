import re

class Lexer:
  WORD = re.compile(r"\w+")

  def scan(self, text):
    out = []
    for m in self.WORD.finditer(text):
      out.append(m.group())
    return out
