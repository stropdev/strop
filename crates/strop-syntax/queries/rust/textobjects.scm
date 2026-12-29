; Rust AST text objects (#351)

(function_item
  body: (block) @function.inner) @function.outer

(closure_expression
  body: (_) @function.inner) @function.outer

(struct_item
  body: (field_declaration_list) @class.inner) @class.outer

(struct_item
  body: (ordered_field_declaration_list) @class.inner) @class.outer

(enum_item
  body: (enum_variant_list) @class.inner) @class.outer

(trait_item
  body: (declaration_list) @class.inner) @class.outer

(impl_item
  body: (declaration_list) @class.inner) @class.outer

(mod_item
  body: (declaration_list) @class.inner) @class.outer

(parameters
  ((_) @parameter.inner) @parameter.outer)

(arguments
  ((_) @parameter.inner) @parameter.outer)

(type_parameters
  ((_) @parameter.inner) @parameter.outer)

(type_arguments
  ((_) @parameter.inner) @parameter.outer)

(field_declaration_list
  (field_declaration) @parameter.inner @parameter.outer)

(line_comment) @comment.outer
(block_comment) @comment.outer
