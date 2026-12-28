; Qued's Kotlin query, authored for tree-sitter-kotlin-ng.
(identifier) @variable
(user_type) @type
(class_declaration name: (identifier) @type)
(function_declaration name: (identifier) @function)
(call_expression (identifier) @function.call)
[(line_comment) (block_comment)] @comment
[(string_literal) (multiline_string_literal) (character_literal)] @string
[(number_literal) (float_literal)] @number
["class" "fun" "val" "var" "if" "else" "when" "for" "while" "return"
 "package" "import" "object" "interface" "in" "is" "as" "try" "catch"
 "finally" "throw" "do"] @keyword
["abstract" "actual" "annotation" "companion" "const" "constructor"
 "crossinline" "data" "dynamic" "enum" "expect" "external" "final"
 "infix" "inline" "inner" "internal" "lateinit" "noinline" "open"
 "operator" "out" "override" "private" "protected" "public" "sealed"
 "suspend" "tailrec" "typealias" "vararg" "where"] @keyword
["!" "!!" "!=" "!==" "!in" "!is" "%" "%=" "&&" "*" "*=" "+"
 "++" "+=" "-" "--" "-=" "->" ".." "..<" "/" "/=" "<" "<="
 "=" "==" "===" ">" ">=" "?." "?:" "||"] @operator
["(" ")" "[" "]" "{" "}" "," "." ":" ";" "::"] @punctuation
