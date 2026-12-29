; C AST text objects (#351)

(function_definition
  body: (compound_statement) @function.inner) @function.outer

(struct_specifier
  body: (field_declaration_list) @class.inner) @class.outer

(enum_specifier
  body: (enumerator_list) @class.inner) @class.outer

(parameter_list
  ((_) @parameter.inner) @parameter.outer)

(argument_list
  ((_) @parameter.inner) @parameter.outer)

(comment) @comment.outer
