; Java AST text objects (#351)

(method_declaration
  body: (block) @function.inner) @function.outer

(constructor_declaration
  body: (constructor_body) @function.inner) @function.outer

(class_declaration
  body: (class_body) @class.inner) @class.outer

(interface_declaration
  body: (interface_body) @class.inner) @class.outer

(enum_declaration
  body: (enum_body) @class.inner) @class.outer

(record_declaration
  body: (class_body) @class.inner) @class.outer

(formal_parameters
  ((_) @parameter.inner) @parameter.outer)

(argument_list
  ((_) @parameter.inner) @parameter.outer)

(line_comment) @comment.outer
(block_comment) @comment.outer
