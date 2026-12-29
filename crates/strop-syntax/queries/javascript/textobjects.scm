; JavaScript AST text objects (#351)

(function_declaration
  body: (statement_block) @function.inner) @function.outer

(generator_function_declaration
  body: (statement_block) @function.inner) @function.outer

(function_expression
  body: (statement_block) @function.inner) @function.outer

(arrow_function
  body: (_) @function.inner) @function.outer

(method_definition
  body: (statement_block) @function.inner) @function.outer

(class_declaration
  body: (class_body) @class.inner) @class.outer

(class
  body: (class_body) @class.inner) @class.outer

(formal_parameters
  ((_) @parameter.inner) @parameter.outer)

(arguments
  ((_) @parameter.inner) @parameter.outer)

(comment) @comment.outer
