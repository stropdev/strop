; Python AST text objects (#351)

(function_definition
  body: (block) @function.inner) @function.outer

(decorated_definition
  definition: (function_definition
    body: (block) @function.inner)) @function.outer

(class_definition
  body: (block) @class.inner) @class.outer

(decorated_definition
  definition: (class_definition
    body: (block) @class.inner)) @class.outer

(parameters
  ((_) @parameter.inner) @parameter.outer)

(argument_list
  ((_) @parameter.inner) @parameter.outer)

(comment) @comment.outer
