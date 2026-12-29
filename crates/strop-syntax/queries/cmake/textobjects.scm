; CMake AST text objects (#351)

(function_def) @function.outer

(macro_def) @function.outer

(argument_list
  (argument) @parameter.inner @parameter.outer)

(line_comment) @comment.outer
(bracket_comment) @comment.outer
