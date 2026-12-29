; Lua AST text objects (#351)

(function_declaration
  body: (block) @function.inner) @function.outer

(function_definition
  body: (block) @function.inner) @function.outer

(parameters
  ((_) @parameter.inner) @parameter.outer)

(arguments
  ((_) @parameter.inner) @parameter.outer)

(comment) @comment.outer
