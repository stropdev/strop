; Strop additions, after the upstream highlights.
(class_specifier name: (type_identifier) @type.definition body: (_))
(function_definition
  declarator: (function_declarator
    declarator: (qualified_identifier name: (identifier) @function.definition)))
(function_definition
  declarator: (reference_declarator
    (function_declarator declarator: [(identifier) (field_identifier)] @function.definition)))
