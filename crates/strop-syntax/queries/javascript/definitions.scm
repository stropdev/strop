; Strop additions, after the upstream highlights.
(function_declaration name: (identifier) @function.definition)
(function_expression name: (identifier) @function.definition)
(generator_function_declaration name: (identifier) @function.definition)
(generator_function name: (identifier) @function.definition)
(method_definition name: [(property_identifier) (private_property_identifier)] @function.definition)
(variable_declarator
  name: (identifier) @function.definition
  value: [(function_expression) (arrow_function) (generator_function)])
(pair
  key: (property_identifier) @function.definition
  value: [(function_expression) (arrow_function) (generator_function)])
(assignment_expression
  left: [(identifier) @function.definition (member_expression property: (property_identifier) @function.definition)]
  right: [(function_expression) (arrow_function) (generator_function)])
