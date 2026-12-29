; Go AST text objects (#351)

(function_declaration
  body: (block) @function.inner) @function.outer

(method_declaration
  body: (block) @function.inner) @function.outer

(func_literal
  body: (block) @function.inner) @function.outer

(type_declaration
  (type_spec
    type: (struct_type
      (field_declaration_list) @class.inner))) @class.outer

(type_declaration
  (type_spec
    type: (interface_type) @class.inner)) @class.outer

(parameter_list
  ((_) @parameter.inner) @parameter.outer)

(argument_list
  ((_) @parameter.inner) @parameter.outer)

(comment) @comment.outer
